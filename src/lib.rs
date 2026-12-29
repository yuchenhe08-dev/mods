use mod_api::{self, ClientHost, GuiContext, Hooks, TouchPhase};
use std::sync::Mutex;

const ITEMS: usize = 9;
const MODULES: [&str; ITEMS] = [
    "信息显示", "坐标显示", "自动疾跑", "性能优化",
    "怪物方框", "方块高亮", "自动打怪", "自动喝药", "飞行",
];
const RANGES: [f64; 4] = [3.0, 4.0, 5.0, 6.0];
const FLY_STEP: f64 = 0.09;

struct State {
    on: [bool; ITEMS],
    sel: usize,
    range: usize,
    heal_threshold: f32,
    last_attack: u64,
    last_heal: u64,
}

static STATE: Mutex<State> = Mutex::new(State {
    on: [false; ITEMS],
    sel: 99,
    range: 1,
    heal_threshold: 14.0,
    last_attack: 0,
    last_heal: 0,
});

fn item_pos(i: usize) -> (i32, i32) {
    (8 + (i % 2) as i32 * 130, 30 + (i / 2) as i32 * 22)
}

fn hit_item(x: i32, y: i32) -> Option<usize> {
    for i in 0..ITEMS {
        let (ix, iy) = item_pos(i);
        if x >= ix && x < ix + 124 && y >= iy && y < iy + 20 {
            return Some(i);
        }
    }
    None
}

fn toggle_or_adjust(i: Option<usize>) {
    let mut s = STATE.lock().unwrap();
    match i {
        Some(idx) => {
            s.on[idx] = !s.on[idx];
            s.sel = idx;
        }
        None => match s.sel {
            6 => s.range = (s.range + 1) % RANGES.len(),
            7 => s.heal_threshold = if s.heal_threshold >= 19.0 { 6.0 } else { s.heal_threshold + 2.0 },
            _ => {}
        },
    }
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

#[derive(Default)]
struct Mod;

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn client_tick_pre(&self, host: &mut dyn ClientHost) {
        let Some(me) = host.local_player_position() else { return };
        let (on, range, last_attack, last_heal, heal_th) = {
            let s = STATE.lock().unwrap();
            (s.on, RANGES[s.range], s.last_attack, s.last_heal, s.heal_threshold)
        };
        let now = host.millis();

        if on[2] {
            let _ = host.set_sprinting(true);
        }

        if on[6] && now.saturating_sub(last_attack) >= 400 {
            if let Some(t) = host.crosshair_entity() {
                if let Some(p) = host.entity_position(t) {
                    if dist(me, p) <= range {
                        let _ = host.swing_attack();
                        STATE.lock().unwrap().last_attack = now;
                    }
                }
            }
        }

        if on[7] && now.saturating_sub(last_heal) >= 1200 {
            if let Some(hp) = host.local_player_health() {
                if hp <= heal_th {
                    let _ = host.use_item();
                    STATE.lock().unwrap().last_heal = now;
                }
            }
        }

        if on[8] {
            let mut p = me;
            p[1] += FLY_STEP;
            let _ = host.set_local_player_position(p);
        }
    }

    fn gui_render_post(&self, _host: &mut dyn ClientHost, ctx: &mut dyn GuiContext) {
        let s = STATE.lock().unwrap();
        for i in 0..ITEMS {
            let (x, y) = item_pos(i);
            let mark = if s.on[i] { "[x]" } else { "[ ]" };
            let mut text = format!("{} {}", mark, MODULES[i]);
            if i == 6 {
                text.push_str(&format!(" {:.0}格", RANGES[s.range]));
            }
            if i == 7 {
                text.push_str(&format!(" 血<{:.0}", s.heal_threshold));
            }
            let color = if s.sel == i { 0xFFFF55 } else { 0xFFFFFF };
            ctx.draw_text(x, y, &text, color);
        }
    }

    fn mouse_click(&self, _host: &mut dyn ClientHost, button: u8, x: i32, y: i32) {
        if button == 0 {
            toggle_or_adjust(hit_item(x, y));
        }
    }

    fn touch_input(&self, host: &mut dyn ClientHost, phase: TouchPhase, x: f64, y: f64) {
        let (w, h) = host.window_size();
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let gx = (x / w * 540.0) as i32;
        let gy = (y / h * 320.0) as i32;
        match phase {
            TouchPhase::Start | TouchPhase::End => toggle_or_adjust(hit_item(gx, gy)),
            _ => {}
        }
    }
}
