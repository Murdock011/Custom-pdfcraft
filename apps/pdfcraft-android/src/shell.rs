//! The desktop `PdfCraftApp` on the Android window. The shell adds what the phone needs around
//! it: touch positions shifted past the system bars, the soft keyboard's text as egui events,
//! dark mode from the system, documents sent by other apps, and save-back to picked documents.

use std::sync::atomic::Ordering;

use craft::platform::open::IntakeSender;
use egui::{Event, ImeEvent, Key, Modifiers};
use pdfcraft_ui_egui::PdfCraftApp;

use crate::bridge::{self, Ime};

/// Android `KeyEvent` codes the keyboard sends.
const KEYCODE_DPAD_UP: i32 = 19;
const KEYCODE_DPAD_DOWN: i32 = 20;
const KEYCODE_DPAD_LEFT: i32 = 21;
const KEYCODE_DPAD_RIGHT: i32 = 22;
const KEYCODE_TAB: i32 = 61;
const KEYCODE_ENTER: i32 = 66;
const KEYCODE_DEL: i32 = 67;
const KEYCODE_ESCAPE: i32 = 111;
const KEYCODE_FORWARD_DEL: i32 = 112;
const KEYCODE_MOVE_HOME: i32 = 122;
const KEYCODE_MOVE_END: i32 = 123;

/// How often (in frames) saved files are compared with their documents.
const SYNC_FRAMES: u32 = 10;

pub struct Shell {
    app: PdfCraftApp,
    intake: IntakeSender,
    /// The text the input method is composing (shown as egui pre-edit text).
    composing: Option<String>,
    frames: u32,
}

impl Shell {
    pub fn new(app: PdfCraftApp, intake: IntakeSender) -> Self {
        Self { app, intake, composing: None, frames: 0 }
    }

    /// The input method's messages as egui events.
    fn ime_events(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        for msg in bridge::take_ime() {
            match msg {
                Ime::Commit(text) => {
                    if self.composing.take().is_some() {
                        out.push(Event::Ime(ImeEvent::Commit(text)));
                    } else {
                        out.push(Event::Text(text));
                    }
                }
                Ime::Compose(text) => {
                    let chars = text.chars().count();
                    out.push(Event::Ime(ImeEvent::Preedit { text: text.clone(), active_range_chars: Some(chars..chars) }));
                    self.composing = Some(text);
                }
                Ime::Finish => {
                    if let Some(text) = self.composing.take() {
                        out.push(Event::Ime(ImeEvent::Commit(text)));
                    }
                }
                Ime::Delete { before, after } => {
                    out.push(Event::Ime(ImeEvent::DeleteSurrounding { before_chars: before, after_chars: after }));
                    out.push(Event::Ime(ImeEvent::Commit(String::new())));
                }
                Ime::Key(code) => {
                    if let Some(key) = key_for(code) {
                        for pressed in [true, false] {
                            out.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
                        }
                    }
                }
            }
        }
        out
    }
}

fn key_for(code: i32) -> Option<Key> {
    Some(match code {
        KEYCODE_DEL => Key::Backspace,
        KEYCODE_FORWARD_DEL => Key::Delete,
        KEYCODE_ENTER => Key::Enter,
        KEYCODE_TAB => Key::Tab,
        KEYCODE_ESCAPE => Key::Escape,
        KEYCODE_DPAD_LEFT => Key::ArrowLeft,
        KEYCODE_DPAD_RIGHT => Key::ArrowRight,
        KEYCODE_DPAD_UP => Key::ArrowUp,
        KEYCODE_DPAD_DOWN => Key::ArrowDown,
        KEYCODE_MOVE_HOME => Key::Home,
        KEYCODE_MOVE_END => Key::End,
        _ => return None,
    })
}

impl eframe::App for Shell {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // Touch arrives in window pixels; the surface sits inside the system-bar padding.
        let ppp = ctx.pixels_per_point();
        let shift = egui::vec2(bridge::INSET_LEFT.load(Ordering::Relaxed) as f32, bridge::INSET_TOP.load(Ordering::Relaxed) as f32) / ppp;
        for e in &mut raw.events {
            match e {
                Event::PointerMoved(p) | Event::PointerButton { pos: p, .. } | Event::Touch { pos: p, .. } => *p -= shift,
                _ => {}
            }
        }
        raw.events.extend(self.ime_events());
        raw.system_theme = Some(if bridge::NIGHT.load(Ordering::Relaxed) { egui::Theme::Dark } else { egui::Theme::Light });
        self.app.raw_input_hook(ctx, raw);
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let incoming = bridge::take_incoming();
        if !incoming.is_empty() {
            self.intake.open(incoming);
        }
        self.app.logic(ctx, frame);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        bridge::UI_STARTED.store(true, Ordering::Relaxed);
        // The GPU failed (a surface error before the first frame): close eframe. `android_main` then keeps the
        // activity up for the driver dialog, without eframe.
        if bridge::GPU_FAILED.load(Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        bridge::set_wake(move || ctx.request_repaint());
        self.app.ui(ui, frame);
        let wants = ui.ctx().output(|o| o.ime.is_some());
        if !wants {
            self.composing = None;
        }
        bridge::WANTS_KEYBOARD.store(wants, Ordering::Relaxed);
        self.frames = self.frames.wrapping_add(1);
        if self.frames % SYNC_FRAMES == 0 {
            bridge::sync_saved();
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.app.save(storage);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.app.on_exit(gl);
    }
}
