//! Android entry point and the JNI exports that `MainActivity.kt` calls.
//!
//! The exports only push onto the `bridge` queues or read and set atomics, so they never block
//! the UI thread. The workspace forbids `unsafe`; the only unsafe here is the `no_mangle`
//! attribute that the NDK entry point and the JNI symbol names need.

use android_activity::{AndroidApp, MainEvent, PollEvent};
use craft::host::Wake;
use craft::platform::open::FileIntake;
use jni::EnvUnowned;
use jni::objects::{JObject, JString};
use jni::sys::{jboolean, jint, jlong};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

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
    let wgpu_setup = match gpu_setup() {
        Ok(setup) => setup,
        Err(e) => {
            // No usable GPU: keep the activity up so Kotlin can show the dialog, instead of exiting silently.
            log::error!("GPU setup failed: {e}");
            bridge::GPU_FAILED.store(true, Ordering::Relaxed);
            keep_alive(&app);
            return;
        }
    };
    let wgpu_options = eframe::WgpuConfiguration { wgpu_setup, ..Default::default() };
    let options = eframe::NativeOptions { android_app: Some(app.clone()), wgpu_options, ..Default::default() };
    // A surface that failed to configure can make wgpu panic on the first paint (`get_current_texture_view`).
    // Catch that here (last-resort guard, the release profile unwinds) so the activity survives it.
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        eframe::run_native(
            "PdfCraft",
            options,
            Box::new(|cc| {
                let ctx = cc.egui_ctx.clone();
                let (intake, sender) = FileIntake::new(Wake::new(move || ctx.request_repaint()));
                let app = pdfcraft_ui_egui::PdfCraftApp::with_intake(&cc.egui_ctx, intake);
                Ok(Box::new(crate::shell::Shell::new(app, sender)) as Box<dyn eframe::App>)
            }),
        )
    }));
    match run {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            log::error!("eframe stopped: {e}");
            bridge::GPU_FAILED.store(true, Ordering::Relaxed);
        }
        Err(_) => {
            log::error!("eframe panicked (graphics surface)");
            bridge::GPU_FAILED.store(true, Ordering::Relaxed);
        }
    }
    if bridge::GPU_FAILED.load(Ordering::Relaxed) {
        keep_alive(&app);
    }
}

/// Keeps the native thread and the activity alive after a GPU failure, without starting eframe again. Pumps the
/// Android event loop until the activity is destroyed (Close in the dialog ends the process from Kotlin).
fn keep_alive(app: &AndroidApp) {
    let mut destroyed = false;
    while !destroyed {
        app.poll_events(Some(Duration::from_millis(250)), |event| {
            if let PollEvent::Main(MainEvent::Destroy) = event {
                destroyed = true;
            }
        });
    }
}

/// Picks the GPU before eframe makes the window: Vulkan when the device has it, else OpenGL ES.
///
/// eframe's own setup would pick an adapter too, but it gives no hook on the device, and wgpu's default
/// error handler panics on any error (a surface that fails to configure is one). So the device is made
/// here with an error handler that logs. An error before the first frame means the window surface could
/// not be set up, so that sets `GPU_FAILED`. Later errors are only logged.
fn gpu_setup() -> Result<eframe::egui_wgpu::WgpuSetup, String> {
    use eframe::wgpu;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN | wgpu::Backends::GL,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN | wgpu::Backends::GL));
    let adapter = adapters
        .iter()
        .find(|a| a.get_info().backend == wgpu::Backend::Vulkan)
        .or_else(|| adapters.iter().find(|a| a.get_info().backend == wgpu::Backend::Gl))
        .cloned()
        .ok_or_else(|| "no Vulkan or OpenGL ES adapter".to_string())?;
    log::info!("GPU adapter: {:?}", adapter.get_info());
    let base = if adapter.get_info().backend == wgpu::Backend::Gl { wgpu::Limits::downlevel_webgl2_defaults() } else { wgpu::Limits::default() };
    // The limits eframe asks for by default (8192-pixel textures, enough for a 4K screen).
    let descriptor = wgpu::DeviceDescriptor {
        label: Some("pdfcraft device"),
        required_limits: wgpu::Limits { max_texture_dimension_2d: 8192, ..base },
        ..Default::default()
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&descriptor)).map_err(|e| format!("request_device: {e}"))?;
    device.on_uncaptured_error(Arc::new(|e: wgpu::Error| {
        log::error!("wgpu error: {e}");
        if !bridge::UI_STARTED.load(Ordering::Relaxed) {
            bridge::GPU_FAILED.store(true, Ordering::Relaxed);
        }
    }));
    Ok(eframe::egui_wgpu::WgpuSetup::Existing(eframe::egui_wgpu::WgpuSetupExisting { instance, adapter, device, queue }))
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

/// Whether the GPU could not be set up: Kotlin shows the "graphics driver isn't supported" dialog.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ai_storyteller_pdfcraft_nativeapp_MainActivity_nativeGpuFailed<'local>(
    _env: EnvUnowned<'local>,
    _this: JObject<'local>,
) -> jboolean {
    bridge::GPU_FAILED.load(Ordering::Relaxed) as jboolean
}

/// A write-back of the document at `uri` ended (`ok` false: it failed). Returns whether a retry is
/// queued, so Kotlin tells the person only about a final failure.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ai_storyteller_pdfcraft_nativeapp_MainActivity_nativeWriteDone<'local>(
    mut env: EnvUnowned<'local>,
    _this: JObject<'local>,
    uri: JString<'local>,
    ok: jboolean,
) -> jboolean {
    let uri = string(&mut env, &uri);
    bridge::write_done(&uri, ok) as jboolean
}
