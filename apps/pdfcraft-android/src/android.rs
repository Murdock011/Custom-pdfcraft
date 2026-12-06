//! Android entry point and the JNI exports that `MainActivity.kt` calls.
//!
//! The exports only push onto the `bridge` queues or read and set atomics, so they never block
//! the UI thread. The workspace forbids `unsafe`; the only unsafe here is the `no_mangle`
//! attribute that the NDK entry point and the JNI symbol names need.

use android_activity::AndroidApp;
use craft::host::Wake;
use craft::platform::open::FileIntake;
use jni::EnvUnowned;
use jni::objects::{JObject, JString};
use jni::sys::{jboolean, jint, jlong};
use std::sync::atomic::Ordering;

use crate::bridge::{self, Ime};

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("pdfcraft"));
    // File dialogs show the system picker (MainActivity) and answer with local copies.
    rfd::set_android_handler(|request| match request {
        rfd::AndroidRequest::Open { many, extensions } => Box::pin(bridge::ask_open(many, &extensions)),
        rfd::AndroidRequest::Save { name, extensions } => Box::pin(bridge::ask_save(&name, &extensions)),
        // The system picker gives folder trees as URIs, not paths: not offered yet.
        rfd::AndroidRequest::Folder => Box::pin(std::future::ready(None)),
    });
    let options = eframe::NativeOptions { android_app: Some(app), ..Default::default() };
    let result = eframe::run_native(
        "PdfCraft",
        options,
        Box::new(|cc| {
            // The framework runtime (pointer arenas, commands, focus, toasts) that the desktop window
            // installs: without it widgets draw but take no taps. One Android window, so no OS windows.
            let spec = craft::ui::InstallSpec::new(craft::host::target::ShellInfo::default(), std::sync::Arc::new(craft::window::system::NoWindows));
            craft::ui::shell::embed::install(&cc.egui_ctx, spec, &pdfcraft_ui_egui::fonts::ui_fonts(pdfcraft_ui_egui::i18n::Lang::EN))
                .map_err(|error| format!("the runtime could not be installed: {error}"))?;
            let ctx = cc.egui_ctx.clone();
            let (intake, sender) = FileIntake::new(Wake::new(move || ctx.request_repaint()));
            let mut app = pdfcraft_ui_egui::PdfCraftApp::with_intake(&cc.egui_ctx, intake);
            app.set_phone_layout(true);
            if on_emulator() {
                // A software-rendered emulator draws a frame in about a second, so a tap's press and
                // release land in frames further apart than egui's click limit.
                cc.egui_ctx.options_mut(|o| o.input_options.max_click_duration = 5.0);
            }
            Ok(Box::new(crate::shell::Shell::new(app, sender)) as Box<dyn eframe::App>)
        }),
    );
    if let Err(e) = result {
        log::error!("eframe stopped: {e}");
    }
}

/// Whether this runs on the Android emulator (its kernel reports `ro.kernel.qemu` or `ro.boot.qemu`).
fn on_emulator() -> bool {
    ["ro.kernel.qemu", "ro.boot.qemu"]
        .iter()
        .any(|key| std::process::Command::new("getprop").arg(key).output().is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim() == "1"))
}

fn string(env: &mut EnvUnowned<'_>, s: &JString<'_>) -> String {
    env.with_env(|env| s.try_to_string(env)).resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

/// `ImeView` -> Rust. `kind`: 0 commit, 1 composing text, 2 finish composing, 3 delete surrounding
/// (`a` before, `b` after, in code points), 4 key press (`a` is the KeyEvent code).
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ai_storyteller_pdfcraft_nativeapp_MainActivity_nativeIme<'local>(
    mut env: EnvUnowned<'local>,
    _this: JObject<'local>,
    kind: jint,
    text: JString<'local>,
    a: jint,
    b: jint,
) {
    let text = string(&mut env, &text);
    let msg = match kind {
        0 => Ime::Commit(text),
        1 => Ime::Compose(text),
        2 => Ime::Finish,
        3 => Ime::Delete { before: a.max(0) as usize, after: b.max(0) as usize },
        4 => Ime::Key(a),
        _ => return,
    };
    bridge::push_ime(msg);
}

/// Whether egui wants the soft keyboard. Kotlin polls it to show or hide the keyboard.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ai_storyteller_pdfcraft_nativeapp_MainActivity_nativeWantsKeyboard<'local>(
    _env: EnvUnowned<'local>,
    _this: JObject<'local>,
) -> jboolean {
    bridge::WANTS_KEYBOARD.load(Ordering::Relaxed) as jboolean
}

/// The next request for Kotlin (see `bridge::take_request`); empty when there is none.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ai_storyteller_pdfcraft_nativeapp_MainActivity_nativeTakeRequest<'local>(
    mut env: EnvUnowned<'local>,
    _this: JObject<'local>,
) -> JString<'local> {
    env.with_env(|env| env.new_string(bridge::take_request())).resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

/// A picker answered: newline-separated local `paths` and their document `uris`; empty when cancelled.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ai_storyteller_pdfcraft_nativeapp_MainActivity_nativePicked<'local>(
    mut env: EnvUnowned<'local>,
    _this: JObject<'local>,
    id: jlong,
    paths: JString<'local>,
    uris: JString<'local>,
    saving: jboolean,
) {
    let paths = string(&mut env, &paths);
    let uris = string(&mut env, &uris);
    bridge::answer(id as u64, &paths, &uris, saving);
}

/// A document another app sent (Open with, Share) was copied to `path`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ai_storyteller_pdfcraft_nativeapp_MainActivity_nativeIncoming<'local>(
    mut env: EnvUnowned<'local>,
    _this: JObject<'local>,
    path: JString<'local>,
    uri: JString<'local>,
) {
    let path = string(&mut env, &path);
    let uri = string(&mut env, &uri);
    bridge::incoming(&path, &uri);
}

/// The app is going to the background: copy saved files back to their documents now.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ai_storyteller_pdfcraft_nativeapp_MainActivity_nativeSyncSaved<'local>(_env: EnvUnowned<'local>, _this: JObject<'local>) {
    bridge::sync_saved();
}

/// The next copy for the system clipboard, prefixed with `c`; empty when there is none.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ai_storyteller_pdfcraft_nativeapp_MainActivity_nativeTakeClip<'local>(
    mut env: EnvUnowned<'local>,
    _this: JObject<'local>,
) -> JString<'local> {
    let out = arboard::android_take_text().map(|t| format!("c{t}")).unwrap_or_default();
    env.with_env(|env| env.new_string(out)).resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

/// The system clipboard's text changed (or the window regained focus).
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ai_storyteller_pdfcraft_nativeapp_MainActivity_nativeClip<'local>(
    mut env: EnvUnowned<'local>,
    _this: JObject<'local>,
    text: JString<'local>,
) {
    let text = string(&mut env, &text);
    arboard::android_set_text(text);
}

/// The system's night mode, at start and on each configuration change.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ai_storyteller_pdfcraft_nativeapp_MainActivity_nativeSetNight<'local>(
    _env: EnvUnowned<'local>,
    _this: JObject<'local>,
    night: jboolean,
) {
    bridge::NIGHT.store(night, Ordering::Relaxed);
    bridge::wake();
}

/// The display density in dpi, at start and on each configuration change. It becomes the native
/// scale egui draws with (egui-winit's override); 0 or a bad value restores winit's own scale.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ai_storyteller_pdfcraft_nativeapp_MainActivity_nativeSetDensity<'local>(
    _env: EnvUnowned<'local>,
    _this: JObject<'local>,
    dpi: jint,
) {
    let ppp = u32::try_from(dpi).ok().filter(|d| *d > 0).map(bridge::pixels_per_point_for_dpi);
    egui_winit::set_native_pixels_per_point_override(ppp);
    bridge::wake();
}

/// Padding that touch positions must be shifted by.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ai_storyteller_pdfcraft_nativeapp_MainActivity_nativeSetInsets<'local>(
    _env: EnvUnowned<'local>,
    _this: JObject<'local>,
    left: jint,
    top: jint,
) {
    bridge::INSET_LEFT.store(left, Ordering::Relaxed);
    bridge::INSET_TOP.store(top, Ordering::Relaxed);
}
