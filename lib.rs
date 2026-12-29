use std::sync::{Mutex, MutexGuard};
use mod_api::{
    ClientHost, ClientTickPreEvent, CrosshairTarget, EntityShadowsEvent, Flow, RenderLevelStage,
    RenderLevelStageEvent, RenderWeatherEvent, TickWeatherEffectsEvent, ViewBobbingEvent,
    WorldDepth, WorldLine, GuiRenderPostEvent, Hooks, KeyRegistration,
    MouseButtonPreEvent, Registrar, RegistrationContext, ScreenRenderPostEvent, SettingSpec,
    TouchInputEvent,
};

const ID: &str = "myclient";
// 模块注册表：加新功能时在这里加名字
const MODULES: [&str; 7] =
    ["信息显示", "坐标显示", "自动疾跑", "性能优化", "怪物方框", "方块高亮", "自动打怪"];
const HUD: usize = 0;
const COORDS: usize = 1;
const SPRINT: usize = 2;
const PERF: usize = 3;
const ESP: usize = 4;
const BLOCKS: usize = 5;
const ATTACK: usize = 6;
// 菜单中开关之后的四个按钮
const ITEMS: usize = 11;
const PER_COL: usize = 6;
const RANGES: [f64; 3] = [2.0, 2.5, 3.0];
const COOLDOWNS: [u64; 3] = [650, 1000, 1600];
const RADIUS: i32 = 12;
const LAYERS: usize = 17;

const MENU_X: f32 = 8.0;
const MENU_Y: f32 = 40.0;
const MENU_W: f32 = 96.0;
const ROW_H: f32 = 18.0;

struct State {
    on: [bool; 7],
    low_hp_first: bool,
    range: usize,
    cooldown: usize,
    block: String,
    layers: [Vec<[i32; 3]>; LAYERS],
    layer: usize,
    mobs: Vec<[f64; 3]>,
    target: Option<([f64; 3], f64, f64)>,
    last_attack: u64,
    open: bool,
    loaded: bool,
    dirty: bool,
    sprinting: bool,
    size: [f32; 2],
    screen_seen: u64,
    last_click: u64,
    frames: u32,
    fps: u32,
    fps_since: u64,
}

static STATE: Mutex<State> = Mutex::new(State {
    on: [true, false, false, false, false, false, false],
    low_hp_first: false,
    range: 2,
    cooldown: 1,
    block: String::new(),
    layers: [const { Vec::new() }; LAYERS],
    layer: 0,
    mobs: Vec::new(),
    target: None,
    last_attack: 0,
    open: false,
    loaded: false,
    dirty: false,
    sprinting: false,
    size: [0.0; 2],
    screen_seen: 0,
    last_click: 0,
    frames: 0,
    fps: 0,
    fps_since: 0,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn screen_up(host: &dyn ClientHost) -> bool {
    host.millis().saturating_sub(state().screen_seen) < 150
}

fn label(s: &State, i: usize) -> String {
    match i {
        0..=6 => format!("{} {}", if s.on[i] { "[开]" } else { "[关]" }, MODULES[i]),
        7 => "选取瞄准方块".to_string(),
        8 => format!("优先: {}", if s.low_hp_first { "残血" } else { "最近" }),
        9 => format!("距离: {:.1}", RANGES[s.range]),
        _ => format!("冷却: {}ms", COOLDOWNS[s.cooldown]),
    }
}

fn item_pos(i: usize) -> [f32; 2] {
    let col = (i / PER_COL) as f32;
    let row = (i % PER_COL + 1) as f32;
    [MENU_X + col * (MENU_W + 4.0), MENU_Y + row * ROW_H]
}

fn inside(p: [f32; 2], at: [f32; 2]) -> bool {
    p[0] >= at[0] && p[0] <= at[0] + MENU_W && p[1] >= at[1] && p[1] < at[1] + ROW_H
}

fn block_name(host: &dyn ClientHost, pos: [i32; 3]) -> Option<String> {
    let level = host.level(host.dimension())?;
    let text = level.block_state(host, pos).and_then(|st| host.block_state_string(st))?;
    Some(text.split('[').next().unwrap_or("").to_string())
}

fn pick_block(host: &dyn ClientHost) {
    if let Some(CrosshairTarget::Block { pos, .. }) = host.crosshair_target() {
        if let Some(name) = block_name(host, [pos.x, pos.y, pos.z]) {
            let mut s = state();
            s.block = name;
            s.on[BLOCKS] = true;
            s.layers.iter_mut().for_each(Vec::clear);
        }
    }
}

// 每 tick 扫描一层，避免卡顿
fn scan_layer(host: &dyn ClientHost, me: [f64; 3]) {
    let (layer, wanted) = {
        let mut s = state();
        s.layer = (s.layer + 1) % LAYERS;
        (s.layer, s.block.clone())
    };
    if wanted.is_empty() {
        return;
    }
    let base = [me[0].floor() as i32, me[1].floor() as i32, me[2].floor() as i32];
    let y = base[1] + layer as i32 - (LAYERS / 2) as i32;
    let mut found = Vec::new();
    for x in base[0] - RADIUS..=base[0] + RADIUS {
        for z in base[2] - RADIUS..=base[2] + RADIUS {
            if found.len() < 16 && block_name(host, [x, y, z]).as_deref() == Some(wanted.as_str()) {
                found.push([x, y, z]);
            }
        }
    }
    state().layers[layer] = found;
}

// 只处理敌对生物，不含玩家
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
        let Some(p) = e.position(host) else {
            continue;
        };
        let dist = distance(me, p);
        if dist > 48.0 || mobs.len() >= 100 {
            continue;
        }
        let hp = host.living(*e).and_then(|l| l.health(host)).map(|h| h as f64).unwrap_or(0.0);
        mobs.push(p);
        let better = match best {
            None => true,
            Some((_, d, h)) => {
                if low_hp_first { hp < h } else { dist < d }
            }
        };
        if better {
            best = Some((p, dist, hp));
        }
    }
    let mut s = state();
    s.mobs = mobs;
    s.target = best;
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

// 准星对着距离内的敌对生物时才出手，不自动转视角
fn can_attack(host: &dyn ClientHost, me: [f64; 3], range: f64) -> bool {
    let Some(CrosshairTarget::Entity { entity, .. }) = host.crosshair_target() else {
        return false;
    };
    let kind = entity.kind(host).map(|k| k.id(host)).unwrap_or_default();
    host.entity_type_is_enemy(&kind)
        && entity.position(host).is_some_and(|p| distance(me, p) <= range)
}

fn push_box(lines: &mut Vec<WorldLine>, min: [f64; 3], size: [f64; 3], color: u32) {
    let corner = |i: usize| {
        [
            min[0] + if i & 1 != 0 { size[0] } else { 0.0 },
            min[1] + if i & 2 != 0 { size[1] } else { 0.0 },
            min[2] + if i & 4 != 0 { size[2] } else { 0.0 },
        ]
    };
    for i in 0..8 {
        for bit in [1, 2, 4] {
            if i & bit == 0 {
                lines.push(WorldLine::new(corner(i), corner(i | bit), color, 1.5, WorldDepth::ThroughWalls));
            }
        }
    }
}

// 第 0 行是菜单按钮，其余是开关与选项
fn click(host: &dyn ClientHost, p: [f32; 2]) -> bool {
    if !host.playing() || screen_up(host) {
        return false;
    }
    let now = host.millis();
    let open = state().open;
    let header = inside(p, [MENU_X, MENU_Y]);
    let item = (0..ITEMS).find(|&i| open && inside(p, item_pos(i)));
    if !header && item.is_none() {
        return false;
    }
    if now.saturating_sub(state().last_click) <= 200 {
        return true;
    }
    state().last_click = now;
    match item {
        None => {
            let mut s = state();
            s.open = !s.open;
        }
        Some(7) => pick_block(host),
        Some(i) => {
            let mut s = state();
            match i {
                8 => s.low_hp_first = !s.low_hp_first,
                9 => s.range = (s.range + 1) % RANGES.len(),
                10 => s.cooldown = (s.cooldown + 1) % COOLDOWNS.len(),
                _ => s.on[i] = !s.on[i],
            }
        }
    }
    state().dirty = true;
    true
}

fn set_sprint(host: &mut dyn ClientHost, down: bool) {
    if host.set_mapping_down("key.sprint", down).is_err() {
        // 调用失败时关闭模块，菜单里会显示为关
        state().on[SPRINT] = false;
    }
}

#[derive(Default)]
struct MyClient;

#[mod_api::horizon_mod]
impl Hooks for MyClient {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        let _ = r.register_setting(SettingSpec::toggle("state", "MyClient 配置", true));
        let _ = r.register_key_mapping(KeyRegistration::new("menu", "key.keyboard.c"));
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _e: &mut ClientTickPreEvent) {
        if host.consume_click(ID, "menu") && host.playing() {
            let mut s = state();
            s.open = !s.open;
        }
        if !host.playing() {
            let mut s = state();
            s.open = false;
            s.sprinting = false;
            return;
        }
        // 读取配置（只读一次）
        if !state().loaded {
            let saved = host.setting(ID, "state");
            let mut s = state();
            if let Some(text) = saved {
                let v: Vec<&str> = text.split(';').collect();
                if v.len() == 5 {
                    for (i, c) in v[0].chars().take(MODULES.len()).enumerate() {
                        s.on[i] = c == '1';
                    }
                    s.low_hp_first = v[1] == "1";
                    s.range = v[2].parse::<usize>().unwrap_or(2) % RANGES.len();
                    s.cooldown = v[3].parse::<usize>().unwrap_or(1) % COOLDOWNS.len();
                    s.block = v[4].to_string();
                }
            }
            s.loaded = true;
        }
        // 保存配置
        let save = {
            let mut s = state();
            let dirty = s.dirty;
            s.dirty = false;
            dirty.then(|| {
                let bits: String = s.on.iter().map(|b| if *b { '1' } else { '0' }).collect();
                let low = u8::from(s.low_hp_first);
                format!("{bits};{low};{};{};{}", s.range, s.cooldown, s.block)
            })
        };
        if let Some(text) = save {
            host.set_setting(ID, "state", &text);
        }
        if let Some(me) = host.local_player().and_then(|p| p.entity().position(host)) {
            let (on, range, wait, last) = {
                let s = state();
                (s.on, RANGES[s.range], COOLDOWNS[s.cooldown], s.last_attack)
            };
            if on[BLOCKS] {
                scan_layer(host, me);
            }
            if on[HUD] || on[ESP] {
                scan_mobs(host, me);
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
        // 自动疾跑：按住前进时按下疾跑键
        let forward = host.mapping_physical_down("key.forward").ok().flatten().unwrap_or(false);
        let want = state().on[SPRINT] && forward && !screen_up(host);
        let owned = state().sprinting;
        let down = host.mapping("key.sprint").ok().flatten().is_some_and(|m| m.down);
        if want && !down {
            state().sprinting = true;
            set_sprint(host, true);
        } else if !want && owned {
            state().sprinting = false;
            set_sprint(host, false);
            // 游戏设置为“切换疾跑”时，需要再按一次才会松开
            if host.mapping("key.sprint").ok().flatten().is_some_and(|m| m.down) {
                set_sprint(host, true);
            }
        }
    }

    fn gui_render_post(&self, host: &dyn ClientHost, event: &mut GuiRenderPostEvent<'_>) {
        if event.gui_hidden || !host.playing() || screen_up(host) {
            return;
        }
        let now = host.millis();
        let (on, open, fps) = {
            let mut s = state();
            s.size = event.batch.size();
            s.frames += 1;
            if now.saturating_sub(s.fps_since) >= 1000 {
                s.fps = s.frames;
                s.frames = 0;
                s.fps_since = now;
            }
            (s.on, s.open, s.fps)
        };
        if on[HUD] {
            let mut msg = format!("FPS: {fps}");
            if let Some(p) = host.local_player() {
                if let Some(hp) = host.living(p.entity()).and_then(|l| l.health(host)) {
                    msg.push_str(&format!("  生命: {hp:.0}"));
                }
                if let Some(food) = p.food(host) {
                    msg.push_str(&format!("  饥饿: {}", food.level));
                }
            }
            if let Some((_, dist, hp)) = state().target {
                let text = format!("目标: {dist:.1}m  生命 {hp:.0}");
                event.batch.text(&text, [8.0, 30.0], 0xFFFF7777, false);
            }
            event.batch.text(&msg, [8.0, 8.0], 0xFFFFFFFF, false);
        }
        if on[COORDS] {
            if let Some(cam) = host.camera() {
                let p = cam.position;
                let msg = format!("视角 X {:.1}  Y {:.1}  Z {:.1}", p[0], p[1], p[2]);
                event.batch.text(&msg, [8.0, 19.0], 0xFFFFFFFF, false);
            }
        }
        event.batch.fill([MENU_X, MENU_Y, MENU_W, ROW_H - 2.0], 0xC0000000);
        event.batch.text("MyClient 菜单", [MENU_X + 6.0, MENU_Y + 5.0], 0xFFFFFF55, false);
        if open {
            for i in 0..ITEMS {
                let [x, y] = item_pos(i);
                let text = label(&state(), i);
                let color = if i < MODULES.len() && on[i] { 0xFF55FF55 } else { 0xFFCCCCCC };
                event.batch.fill([x, y, MENU_W, ROW_H - 2.0], 0xA0000000);
                event.batch.text(&text, [x + 4.0, y + 4.0], color, false);
            }
        }
    }

    fn render_level_stage(&self, _host: &dyn ClientHost, event: &mut RenderLevelStageEvent<'_>) {
        if !matches!(event.stage, RenderLevelStage::AfterLevel) {
            return;
        }
        let mut lines = Vec::new();
        {
            let s = state();
            if s.on[ESP] {
                for p in &s.mobs {
                    let red = s.target.is_some_and(|t| t.0 == *p);
                    let color = if red { 0xFFFF3333 } else { 0xFFFFFFFF };
                    // 固定尺寸的近似框
                    push_box(&mut lines, [p[0] - 0.3, p[1], p[2] - 0.3], [0.6, 1.8, 0.6], color);
                }
            }
            if s.on[BLOCKS] {
                for b in s.layers.iter().flatten().take(200) {
                    let min = [b[0] as f64, b[1] as f64, b[2] as f64];
                    push_box(&mut lines, min, [1.0, 1.0, 1.0], 0xFF33FFFF);
                }
            }
        }
        if !lines.is_empty() {
            let _ = event.draw.lines(&lines);
        }
    }

    // 性能优化：关闭天气、实体阴影和视角摇晃
    fn render_weather(&self, _host: &mut dyn ClientHost, _e: &mut RenderWeatherEvent<'_>) -> Flow {
        if state().on[PERF] { Flow::Cancel } else { Flow::Continue }
    }

    fn tick_weather_effects(&self, _host: &mut dyn ClientHost, _e: &mut TickWeatherEffectsEvent<'_>) -> Flow {
        if state().on[PERF] { Flow::Cancel } else { Flow::Continue }
    }

    fn entity_shadows(&self, _host: &dyn ClientHost, _e: &mut EntityShadowsEvent) -> Flow {
        if state().on[PERF] { Flow::Cancel } else { Flow::Continue }
    }

    fn view_bobbing(&self, _host: &dyn ClientHost, event: &mut ViewBobbingEvent) {
        if state().on[PERF] {
            event.bob_view = false;
            event.strength = 0.0;
        }
    }

    fn screen_render_post(&self, host: &dyn ClientHost, _e: &mut ScreenRenderPostEvent<'_>) {
        state().screen_seen = host.millis();
    }

    fn touch_input(&self, host: &mut dyn ClientHost, event: &mut TouchInputEvent) -> Flow {
        if event.cancelled || event.phase != 0 {
            return Flow::Continue;
        }
        let size = state().size;
        let p = [event.point[0] * size[0], event.point[1] * size[1]];
        if click(host, p) { Flow::Cancel } else { Flow::Continue }
    }

    fn mouse_button_pre(&self, host: &mut dyn ClientHost, event: &mut MouseButtonPreEvent) -> Flow {
        if event.button != 0 || !event.pressed {
            return Flow::Continue;
        }
        let p = host.cursor();
        if click(host, p) { Flow::Cancel } else { Flow::Continue }
    }
}
