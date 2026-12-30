use mod_api::{self, ClientHost, GuiContext, Hooks};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LINES: usize = 5;
const LIFE_MS: u128 = 15_000;

#[derive(Clone, Copy, PartialEq)]
enum Phase { Closed, Typing, Confirm }

struct Line {
    name: String,
    dst: String,
    at: u128,
}

struct Ui {
    phase: Phase,
    buf: String,
    composing: String,
    out: String,
    lines: VecDeque<Line>,
}

static UI: Mutex<Ui> = Mutex::new(Ui {
    phase: Phase::Closed,
    buf: String::new(),
    composing: String::new(),
    out: String::new(),
    lines: VecDeque::new(),
});

const BTN_TRANS: (f64, f64, f64, f64) = (200.0, 170.0, 100.0, 28.0);
const BTN_SKIP: (f64, f64, f64, f64) = (320.0, 170.0, 100.0, 28.0);

fn inside(r: (f64, f64, f64, f64), x: f64, y: f64) -> bool {
    x >= r.0 && x <= r.0 + r.2 && y >= r.1 && y <= r.1 + r.3
}

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

fn translate(text: &str) -> String {
    use std::io::Read;
    let escaped = text.replace('\\', "\\\\").replace('"', "\\\"");
    let body = format!(
        "{{\"model\":\"gpt-4o-mini\",\"messages\":[{{\"role\":\"user\",\"content\":\"把下面文字翻译成简体中文，只输出译文：{}\"}}]}}",
        escaped
    );
    match ureq::post("https://你的接口/v1/chat/completions")
        .header("Authorization", "Bearer 你的KEY")
        .header("Content-Type", "application/json")
        .send_string(&body)
    {
        Ok(mut r) => {
            let mut s = String::new();
            let _ = r.body_mut().read_to_string(&mut s);
            s
        }
        Err(e) => format!("[翻译失败] {}", e),
    }
}

#[derive(Default)]
struct Mod;

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn screen_key_pressed_pre(&self, key: &str) -> bool {
        let mut ui = UI.lock().unwrap();
        match key {
            "KeyC" if ui.phase == Phase::Closed => {
                ui.phase = Phase::Typing;
                ui.buf.clear();
                ui.out.clear();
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

    fn screen_ime_preedit_pre(&self, text: &str) -> bool {
        let mut ui = UI.lock().unwrap();
        if ui.phase != Phase::Typing { return false; }
        ui.composing = text.to_string();
        true
    }

    fn screen_ime_commit_pre(&self, text: &str) -> bool {
        let mut ui = UI.lock().unwrap();
        if ui.phase != Phase::Typing { return false; }
        ui.buf.push_str(text);
        ui.composing.clear();
        true
    }

    fn client_chat_received(
        &self,
        _host: &mut dyn ClientHost,
        event: &mut mod_api::ClientChatReceivedEvent<'_>,
    ) {
        if event.system {
            return;
        }
        let name = event.sender.to_string();
        let text = event.message.to_string();
        let dst = translate(&text);
        let mut ui = UI.lock().unwrap();
        ui.lines.push_back(Line { name, dst, at: now_ms() });
        while ui.lines.len() > MAX_LINES {
            ui.lines.pop_front();
        }
    }

    fn gui_render_post(&self, host: &mut dyn ClientHost, ctx: &mut dyn GuiContext) {
        let (w, _h) = host.window_size();
        let ui = UI.lock().unwrap();

        let right = (w - 280.0).max(20.0);
        let mut y = 30.0;
        for line in ui.lines.iter().rev() {
            if now_ms().saturating_sub(line.at) > LIFE_MS { continue; }
            ctx.draw_text(right, y, &format!("{}:", line.name), 0xFFD866);
            ctx.draw_text(right, y + 14.0, &line.dst, 0xFFFFFF);
            y += 38.0;
        }

        match ui.phase {
            Phase::Closed => {}
            Phase::Typing => {
                ctx.draw_text(20.0, 40.0, "输入内容（系统拼音可用）", 0xFFFFFF);
                ctx.draw_text(20.0, 66.0, &format!("[{}]", ui.buf), 0xFFFF55);
                if !ui.composing.is_empty() {
                    ctx.draw_text(20.0, 92.0, &format!("拼写中: {}", ui.composing), 0xFFDD55);
                }
                ctx.draw_text(20.0, 122.0, "Enter 下一步  Esc 取消", 0xAAAAAA);
            }
            Phase::Confirm => {
                ctx.draw_text(180.0, 136.0, "要翻译后再发送吗？", 0xFFFFFF);
                ctx.draw_text(BTN_TRANS.0, BTN_TRANS.1, "[ 翻译 ]", 0x55FF55);
                ctx.draw_text(BTN_SKIP.0, BTN_SKIP.1, "[ 不译 ]", 0xFFAA55);
                if !ui.out.is_empty() {
                    ctx.draw_text(20.0, 220.0, &ui.out, 0x88CCFF);
                }
            }
        }
    }

    fn mouse_click(&self, _host: &mut dyn ClientHost, button: u8, x: f64, y: f64) {
        if button != 0 { return; }
        let mut ui = UI.lock().unwrap();
        if ui.phase != Phase::Confirm { return; }
        if inside(BTN_TRANS, x, y) {
            ui.out = translate(&ui.buf);
            ui.phase = Phase::Closed;
        } else if inside(BTN_SKIP, x, y) {
            ui.out = ui.buf.clone();
            ui.phase = Phase::Closed;
        }
    }

    fn touch_input(&self, _host: &mut dyn ClientHost, phase: mod_api::TouchPhase, x: f64, y: f64) {
        if phase != mod_api::TouchPhase::End { return; }
        let mut ui = UI.lock().unwrap();
        if ui.phase != Phase::Confirm { return; }
        if inside(BTN_TRANS, x, y) {
            ui.out = translate(&ui.buf);
            ui.phase = Phase::Closed;
        } else if inside(BTN_SKIP, x, y) {
            ui.out = ui.buf.clone();
            ui.phase = Phase::Closed;
        }
    }
}
