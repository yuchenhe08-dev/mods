use horizon_mod_api::*;

const HUD: usize = 0;
const COORDS: usize = 1;
const SPRINT: usize = 2;
const PERF: usize = 3;
const ESP: usize = 4;
const BLOCKS: usize = 5;
const ATTACK: usize = 6;
const HEAL: usize = 7;
const FLY: usize = 8;
const ITEMS: usize = 9;

const MODULES: [&str; ITEMS] = [
    "信息显示", "坐标显示", "自动疾跑", "性能优化",
    "怪物方框", "方块高亮", "自动打怪", "自动喝药", "飞行",
];

const RANGES: [f64; 4] = [3.0, 4.0, 5.0, 6.0];
const COOLDOWNS: [u64; 3] = [250, 500, 750];
const LAYERS: usize = 4;

struct State {
    on: [bool; ITEMS],
    sel: usize,
    range: usize,
    cooldown: usize,
    low_hp_first: bool,
    heal_threshold: f32,
    last_attack: u64,
    last_heal: u64,
    layer: usize,
    block: Vec<[i32; 3]>,
    mobs: Vec<[f64; 3]>,
    target: Option<([f64; 3], f64, f64)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    on: [false; ITEMS],
    sel: 0,
    range: 1,
    cooldown: 1,
    low_hp_first: false,
    heal_threshold: 14.0,
    last_attack: 0,
    last_heal: 0,
    layer: 0,
    block: Vec::new(),
    mobs: Vec::new(),
    target: None,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap()
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn screen_up(host: &dyn ClientHost) -> bool {
    host.current_screen().is_some()
}

fn item_pos(i: usize) -> [i32; 2] {
    let col = (i % 2) as i32;
    let row = (i / 2) as i32;
    [8 + col * 110, 40 + row * 22]
}

fn label(s: &State, i: usize) -> String {
    let mark = if s.on[i] { "[x]" } else { "[ ]" };
    let mut t = format!("{} {}", mark, MODULES[i]);
    if i == ATTACK {
        t.push_str(&format!("  距离{:.0}", RANGES[s.range]));
    }
    if i == HEAL {
        t.push_str(&format!("  阈值{:.0}", s.heal_threshold));
    }
    t
}

// ---------- 扫描 ----------

fn scan_layer(host: &dyn ClientHost, me: [f64; 3]) {
    let (layer, old) = {
        let mut s = state();
        let layer = s.layer;
        s.layer = (s.layer + 1) % LAYERS;
        (layer, s.block.clone())
    };
    let _ = old;
    let base = [me[0].floor() as i32, me[1].floor() as i32 - layer as i32, me[2].floor() as i32];
    let mut found = Vec::new();
    for dx in -6..=6 {
        for dz in -6..=6 {
            let p = [base[0] + dx, base[1], base[2] + dz];
            if let Some(b) = host.block_at(host.dimension(), p) {
                if b.id(host) != "minecraft:air" {
                    found.push(p);
                }
            }
        }
    }
    state().block = found;
}

fn scan_mobs(host: &dyn ClientHost, me: [f64; 3]) {
    let Some(list) = host.level(host.dimension()).and_then(|l| l.all_entities(host)) else {
        return;
    };
    let low_hp_first = state().low_hp_first;
    let mut mobs = Vec::new();
    let mut best: Option<([f64; 3], f64, f64)> = None;
    for e in &list {
        let kind = e.kind(host).map(|k| k.id(host)).unwrap_or_default();
        if !host.entity_type_is_enemy(&kind) {
            continue;
        }
        let Some(p) = e.position(host) else { continue };
        let dist = distance(me, p);
        if dist > 24.0 || mobs.len() >= 100 {
            continue;
        }
        let hp = host
            .living(*e)
            .and_then(|l| l.health(host))
            .map(|h| h as f64)
            .unwrap_or(0.0);
        mobs.push(p);
        let better = match best {
            None => true,
            Some((_, d, h)) => if low_hp_first { hp < h } else { dist < d },
        };
        if better {
            best = Some((p, dist, hp));
        }
    }
    let mut s = state();
    s.mobs = mobs;
    s.target = best;
}

fn can_attack(host: &dyn ClientHost, me: [f64; 3], range: f64) -> bool {
    let Some(CrosshairTarget::Entity { entity, .. }) = host.crosshair_target() else {
        return false;
    };
    let kind = entity.kind(host).map(|k| k.id(host)).unwrap_or_default();
    host.entity_type_is_enemy(&kind)
        && entity.position(host).is_some_and(|p| distance(me, p) <= range)
}

// ---------- 自动喝药 ----------

fn auto_heal(host: &dyn ClientHost, threshold: f32) {
    let Some(player) = host.local_player() else { return };
    let Some(living) = player.entity().living() else { return };
    let Some(hp) = living.health(host) else { return };
    if hp > threshold {
        return;
    }
    let now = host.millis();
    if now.saturating_sub(state().last_heal) < 1200 {
        return;
    }
    // 尝试切换到药水栏并右键；具体 API 名可能需要调整
    if host.select_hotbar_item("minecraft:potion").is_ok() {
        let _ = host.click_mapping("key.use");
        state().last_heal = now;
    }
}

// ---------- 飞行 ----------

fn fly_tick(host: &dyn ClientHost) {
    if !host.playing() || screen_up(host) {
        return;
    }
    // 优先鞘翅滑翔，服务端完全合法
    if host.on_ground().unwrap_or(true) {
        let _ = host.click_mapping("key.jump");
    }
    let _ = host.start_local_player_gliding();
}

// ---------- 钩子 ----------

#[no_mangle]
pub fn client_tick_pre(host: &dyn ClientHost) {
    let Some(me) = host.local_player().and_then(|p| p.entity().position(host)) else {
        return;
    };
    let (on, range, wait, last, heal_th) = {
        let s = state();
        (s.on, RANGES[s.range], COOLDOWNS[s.cooldown], s.last_attack, s.heal_threshold)
    };

    if on[SPRINT] {
        let _ = host.set_sprint(true);
    }
    if on[BLOCKS] {
        scan_layer(host, me);
    }
    if on[HUD] || on[ESP] || on[ATTACK] {
        scan_mobs(host, me);
    }
    if on[HEAL] {
        auto_heal(host, heal_th);
    }
    if on[FLY] {
        fly_tick(host);
    }

    let now = host.millis();
    if on[ATTACK]
        && now.saturating_sub(last) >= wait
        && !screen_up(host)
        && can_attack(host, me, range)
    {
        let _ = host.click_mapping("key.attack");
        state().last_attack = now;
    }
}

#[no_mangle]
pub fn gui_render_post(host: &dyn ClientHost, ctx: &mut GuiContext) {
    let snap = state();
    if !snap.on[HUD] && !snap.on[COORDS] && snap.sel == usize::MAX {
        return;
    }
    // 菜单
    for i in 0..ITEMS {
        let [x, y] = item_pos(i);
        let text = label(&snap, i);
        ctx.text(x, y, &text, if snap.sel == i { 0xFFFF55 } else { 0xFFFFFF });
    }
    drop(snap);
}

#[no_mangle]
pub fn click(host: &dyn ClientHost, button: u8, x: i32, y: i32) {
    if button != 0 {
        return;
    }
    for i in 0..ITEMS {
        let [ix, iy] = item_pos(i);
        if x >= ix && x < ix + 104 && y >= iy && y < iy + 18 {
            let mut s = state();
            s.on[i] = !s.on[i];
            s.sel = i;
            return;
        }
    }
    // 右键循环设置
    let mut s = state();
    if s.sel == ATTACK {
        s.range = (s.range + 1) % RANGES.len();
    } else if s.sel == HEAL {
        s.heal_threshold = if s.heal_threshold >= 19.0 { 6.0 } else { s.heal_threshold + 2.0 };
    }
    let _ = host;
}
