use std::sync::{Mutex, MutexGuard};
use mod_api::{
    ClientHost, ClientTickPreEvent, Flow, GuiRenderPostEvent, Hooks, KeyRegistration,
    MouseButtonPreEvent, Registrar, RegistrationContext, ScreenRenderPostEvent, SettingSpec,
    TouchInputEvent,
};

const ID: &str = "myclient";
// 模块注册表：加新功能时在这里加名字
const MODULES: [&str; 3] = ["信息显示", "坐标显示", "自动疾跑"];
const HUD: usize = 0;
const COORDS: usize = 1;
const SPRINT: usize = 2;

const MENU_X: f32 = 8.0;
const MENU_Y: f32 = 40.0;
const MENU_W: f32 = 100.0;
const ROW_H: f32 = 20.0;

struct State {
    on: [bool; 3],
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
    on: [true, false, false],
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

// 第 0 行是菜单按钮，1..=3 是模块开关
fn click(host: &dyn ClientHost, p: [f32; 2]) -> bool {
    if !host.playing() || screen_up(host) {
        return false;
    }
    let now = host.millis();
    let mut s = state();
    if p[0] < MENU_X || p[0] > MENU_X + MENU_W || p[1] < MENU_Y {
        return false;
    }
    let row = ((p[1] - MENU_Y) / ROW_H) as usize;
    let rows = if s.open { MODULES.len() + 1 } else { 1 };
    if row >= rows {
        return false;
    }
    if now.saturating_sub(s.last_click) > 200 {
        s.last_click = now;
        if row == 0 {
            s.open = !s.open;
        } else {
            s.on[row - 1] = !s.on[row - 1];
            s.dirty = true;
        }
    }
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
                let bits: Vec<char> = text.chars().collect();
                if bits.len() == MODULES.len() {
                    for (i, c) in bits.iter().enumerate() {
                        s.on[i] = *c == '1';
                    }
                }
            }
            s.loaded = true;
        }
        // 保存配置
        let save = {
            let mut s = state();
            let dirty = s.dirty;
            s.dirty = false;
            dirty.then(|| s.on.iter().map(|b| if *b { '1' } else { '0' }).collect::<String>())
        };
        if let Some(text) = save {
            host.set_setting(ID, "state", &text);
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
            let msg = format!("MyClient  FPS: {fps}");
            event.batch.text(&msg, [8.0, 8.0], 0xFFFFFFFF, false);
        }
        if on[COORDS] {
            if let Some(cam) = host.camera() {
                let p = cam.position;
                let msg = format!("视角 X {:.1}  Y {:.1}  Z {:.1}", p[0], p[1], p[2]);
                event.batch.text(&msg, [8.0, 22.0], 0xFFFFFFFF, false);
            }
        }
        event.batch.fill([MENU_X, MENU_Y, MENU_W, ROW_H - 2.0], 0xC0000000);
        event.batch.text("MyClient 菜单", [MENU_X + 6.0, MENU_Y + 5.0], 0xFFFFFF55, false);
        if open {
            for (i, name) in MODULES.iter().enumerate() {
                let y = MENU_Y + ROW_H * (i + 1) as f32;
                let color = if on[i] { 0xFF55FF55 } else { 0xFFAAAAAA };
                let label = format!("{} {name}", if on[i] { "[开]" } else { "[关]" });
                event.batch.fill([MENU_X, y, MENU_W, ROW_H - 2.0], 0xA0000000);
                event.batch.text(&label, [MENU_X + 6.0, y + 5.0], color, false);
            }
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
