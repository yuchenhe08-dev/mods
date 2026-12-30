use mod_api::{self, ClientHost, GuiContext, Hooks};
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq)]
enum Phase { Closed, Typing, Confirm }

struct Ui {
    phase: Phase,
    buf: String,
    composing: String,
    lines: Vec<String>,
}

static UI: Mutex<Ui> = Mutex::new(Ui {
    phase: Phase::Closed,
    buf: String::new(),
    composing: String::new(),
    lines: Vec::new(),
});

const BTN_TRANS: (f64, f64, f64, f64) = (200.0, 176.0, 104.0, 28.0);
const BTN_SKIP: (f64, f64, f64, f64) = (324.0, 176.0, 104.0, 28.0);

fn inside(r: (f64, f64, f64, f64), x: f64, y: f64) -> bool {
    x >= r.0 && x <= r.0 + r.2 && y >= r.1 && y <= r.1 + r.3
}

#[derive(Default)]
struct Mod;

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn input_key(&self, _host: &mut dyn ClientHost, key: &str, pressed: bool) -> bool {
        if !pressed { return false; }
        let mut ui = UI.lock().unwrap();
        match key {
            "KeyC" if ui.phase == Phase::Closed => {
                ui.phase = Phase::Typing;
                ui.buf.clear();
                true
            }
            "Backspace" if ui.phase == Phase::Typing => { ui.buf.pop(); true }
            "Enter" if ui.phase == Phase::Typing => { ui.phase = Phase::Confirm; true }
            "Escape" => {
                ui.phase = Phase::Closed;
                ui.buf.clear();
                ui.composing.clear();
                true
            }
            _ => false,
        }
    }

    fn char_input(&self, _host: &mut dyn ClientHost, c: char) -> bool {
        let mut ui = UI.lock().unwrap();
        if ui.phase != Phase::Typing { return false; }
        ui.buf.push(c);
        true
    }

    fn client_chat_received(
        &self,
        _host: &mut dyn ClientHost,
        event: &mut mod_api::ClientChatReceivedEvent<'_>,
    ) {
        if event.system { return; }
        let line = format!("{}: {}", event.sender, event.message);
        let mut ui = UI.lock().unwrap();
        ui.lines.push(line);
        while ui.lines.len() > 6 {
            ui.lines.remove(0);
        }
    }

    fn gui_render_post(&self, host: &mut dyn ClientHost, ctx: &mut dyn GuiContext) {
        let (w, _h) = host.window_size();
        let ui = UI.lock().unwrap();

        let right = (w - 300.0).max(16.0);
        let mut y = 24.0;
        for line in ui.lines.iter().rev() {
            ctx.draw_text(right, y, line, 0xFFFFFF);
            y += 18.0;
        }

        match ui.phase {
            Phase::Closed => {}
            Phase::Typing => {
                ctx.draw_text(20.0, 40.0, "输入内容（系统拼音可用）", 0xFFFFFF);
                ctx.draw_text(20.0, 66.0, &format!("[{}]", ui.buf), 0xFFFF55);
                if !ui.composing.is_empty() {
                    ctx.draw_text(20.0, 92.0, &format!("拼写中: {}", ui.composing), 0xFFDD55);
                }
                ctx.draw_text(20.0, 124.0, "Enter 下一步   Esc 取消", 0xAAAAAA);
            }
            Phase::Confirm => {
                ctx.draw_text(196.0, 144.0, "要翻译后再发送吗？", 0xFFFFFF);
                ctx.draw_text(BTN_TRANS.0, BTN_TRANS.1, "[ 翻译 ]", 0x55FF55);
                ctx.draw_text(BTN_SKIP.0, BTN_SKIP.1, "[ 不译 ]", 0xFFAA55);
            }
        }
    }

    fn mouse_click(&self, _host: &mut dyn ClientHost, button: u8, x: f64, y: f64) {
        if button != 0 { return; }
        self.handle_confirm(x, y);
    }

    fn touch_input(&self, _host: &mut dyn ClientHost, phase: mod_api::TouchPhase, x: f64, y: f64) {
        if phase != mod_api::TouchPhase::End { return; }
        self.handle_confirm(x, y);
    }
}

impl Mod {
    fn handle_confirm(&self, x: f64, y: f64) {
        let mut ui = UI.lock().unwrap();
        if ui.phase != Phase::Confirm { return; }
        if inside(BTN_TRANS, x, y) {
            // TODO: 这里接翻译 API，把译文塞进 ui.buf 再发送
            ui.lines.push(format!("[待翻译] {}", ui.buf));
            ui.phase = Phase::Closed;
        } else if inside(BTN_SKIP, x, y) {
            ui.lines.push(format!("[发送] {}", ui.buf));
            ui.phase = Phase::Closed;
        }
    }
}
