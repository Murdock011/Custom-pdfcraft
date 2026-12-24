//! State shared between the Kotlin activity (through the JNI exports in `android.rs`) and the
//! egui shell (`shell.rs`). Nothing here blocks: JNI calls only push onto queues or set atomics,
//! and the UI thread drains them once per frame.
//!
//! Files: Android hands out documents as `content://` URIs, but PdfCraft opens and saves paths.
//! So each document the person picks is copied to a local file, and the local file is *linked*
//! to its URI. When PdfCraft saves the local file (its modification time changes), the shell asks
//! Kotlin to copy it back to the URI: Save writes to the document the person picked.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::task::{Context, Poll, Waker};
use std::time::SystemTime;

/// System-bar padding (window pixels) that touch positions must be shifted by.
pub static INSET_LEFT: AtomicI32 = AtomicI32::new(0);
pub static INSET_TOP: AtomicI32 = AtomicI32::new(0);
/// Whether the system is in dark mode.
pub static NIGHT: AtomicBool = AtomicBool::new(false);
/// Whether egui wants text input (a text field has focus). Kotlin polls it for the soft keyboard.
pub static WANTS_KEYBOARD: AtomicBool = AtomicBool::new(false);
/// The GPU could not be set up (no adapter, or the window surface failed before the first frame). Kotlin
/// shows a dialog for it (`nativeGpuFailed`).
pub static GPU_FAILED: AtomicBool = AtomicBool::new(false);
/// Whether eframe has run the first `ui` call, i.e. the window surface was set up (see `android::gpu_setup`).
pub static UI_STARTED: AtomicBool = AtomicBool::new(false);

static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Sets how to wake the event loop (on the first frame).
pub fn set_wake(f: impl Fn() + Send + Sync + 'static) {
    let _ = WAKE.set(Box::new(f));
}

/// Wakes the event loop, which sleeps until an event arrives (a no-op before the first frame).
pub fn wake() {
    if let Some(f) = WAKE.get() {
        f();
    }
}

/// egui's native pixels per point for an Android density in dpi (160 dpi is 1 point per pixel).
pub fn pixels_per_point_for_dpi(dpi: u32) -> f32 {
    dpi as f32 / 160.0
}

// ---------------------------------------------------------------------------------------------
// Requests for Kotlin

static OUTBOX: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// Queues a request line for Kotlin (`MainActivity.nextRequest`).
fn request(line: String) {
    lock(&OUTBOX).push_back(line);
}

/// The next request for Kotlin; empty when there is none. Fields are tab separated:
/// `open\t<id>\t<many 0|1>\t<mime,..>`, `save\t<id>\t<name>\t<mime>`, `write\t<uri>\t<path>`.
pub fn take_request() -> String {
    lock(&OUTBOX).pop_front().unwrap_or_default()
}

/// The MIME type Android's picker filters by, for a file extension.
pub fn mime_for(ext: &str) -> &'static str {
    match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "tif" | "tiff" => "image/tiff",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "txt" => "text/plain",
        "html" | "htm" => "text/html",
        "xml" | "xfdf" => "text/xml",
        "fdf" => "application/vnd.fdf",
        "json" => "application/json",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "*/*",
    }
}

/// The picker's MIME list for `extensions`: `*/*` alone when any is unknown or none is given.
pub fn mimes_for(extensions: &[String]) -> String {
    let mut mimes: Vec<&str> = Vec::new();
    for ext in extensions {
        let mime = mime_for(ext);
        if mime == "*/*" {
            return "*/*".into();
        }
        if !mimes.contains(&mime) {
            mimes.push(mime);
        }
    }
    if mimes.is_empty() { "*/*".into() } else { mimes.join(",") }
}

// ---------------------------------------------------------------------------------------------
// Picker answers

#[derive(Default)]
struct SlotState {
    answer: Option<Option<Vec<PathBuf>>>,
    waker: Option<Waker>,
}

type Slot = Arc<Mutex<SlotState>>;

static SLOTS: Mutex<Option<HashMap<u64, Slot>>> = Mutex::new(None);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// A picker answer still to come from Kotlin.
pub struct Answer(Slot);

impl Future for Answer {
    type Output = Option<Vec<PathBuf>>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = lock(&self.0);
        match state.answer.take() {
            Some(answer) => Poll::Ready(answer),
            None => {
                state.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

fn new_slot() -> (u64, Answer) {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let slot = Slot::default();
    lock(&SLOTS).get_or_insert_with(HashMap::new).insert(id, slot.clone());
    (id, Answer(slot))
}

/// Asks Kotlin for the system Open picker; the answer is the local copies of the picked documents.
pub fn ask_open(many: bool, extensions: &[String]) -> Answer {
    let (id, answer) = new_slot();
    request(format!("open\t{id}\t{}\t{}", u8::from(many), mimes_for(extensions)));
    answer
}

/// Asks Kotlin for the system Save picker (Create document) for `name`; the answer is the local
/// path to write, linked to the new document.
pub fn ask_save(name: &str, extensions: &[String]) -> Answer {
    let (id, answer) = new_slot();
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().into_owned()).or_else(|| extensions.first().cloned());
    let mime = ext.as_deref().map_or("application/octet-stream", |e| match mime_for(e) {
        "*/*" => "application/octet-stream",
        mime => mime,
    });
    request(format!("save\t{id}\t{}\t{mime}", name.replace(['\t', '\n'], " ")));
    answer
}

/// Kotlin answered picker `id`: `paths` and `uris` are newline separated and pair up; both empty
/// when the person cancelled. Each path is linked to its URI. `saving`: the file is about to be
/// written, so the first time it changes counts as a save.
pub fn answer(id: u64, paths: &str, uris: &str, saving: bool) {
    let paths: Vec<PathBuf> = paths.lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect();
    for (path, uri) in paths.iter().zip(uris.lines()) {
        link(path, uri, saving);
    }
    let slot = lock(&SLOTS).as_mut().and_then(|slots| slots.remove(&id));
    if let Some(slot) = slot {
        let mut state = lock(&slot);
        state.answer = Some(if paths.is_empty() { None } else { Some(paths) });
        if let Some(waker) = state.waker.take() {
            waker.wake();
        }
    }
    wake();
}

// ---------------------------------------------------------------------------------------------
// Links from local copies to documents, and save-back

struct Link {
    uri: String,
    /// The local file's modification time when last in step with the document; `None` for a
    /// Save target not written yet.
    synced: Option<SystemTime>,
    /// Write-backs of the current change that failed in a row.
    failures: u32,
    /// `sync_saved` calls to skip before this link is looked at again (the wait after a failed write).
    wait: u32,
}

/// How many times a failed write-back is tried again before it waits for the next save.
const MAX_RETRIES: u32 = 3;
/// `sync_saved` calls to wait before a retry, per failure so far.
const RETRY_WAIT: u32 = 3;

static LINKS: Mutex<Option<HashMap<PathBuf, Link>>> = Mutex::new(None);

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Links the local file `path` to the document `uri`.
pub fn link(path: &Path, uri: &str, saving: bool) {
    if uri.is_empty() {
        return;
    }
    let synced = if saving { None } else { modified(path) };
    lock(&LINKS).get_or_insert_with(HashMap::new).insert(path.to_path_buf(), Link { uri: uri.to_string(), synced, failures: 0, wait: 0 });
}

/// Queues a copy back to its document for each linked file that changed since it was last in
/// step. Called now and then from the UI thread.
pub fn sync_saved() {
    let mut links = lock(&LINKS);
    let Some(links) = links.as_mut() else { return };
    for (path, link) in links.iter_mut() {
        if link.wait > 0 {
            link.wait -= 1;
            continue;
        }
        let Some(now) = modified(path) else { continue };
        if link.synced != Some(now) {
            link.synced = Some(now);
            request(format!("write\t{}\t{}", link.uri, path.display()));
        }
    }
}

/// Kotlin finished writing the local copy back to the document `uri`. After a failure the copy is
/// queued again a few `sync_saved` calls later, up to `MAX_RETRIES` times; then it waits for the
/// next save. Returns whether a retry is queued, so Kotlin tells the person only about a final failure.
pub fn write_done(uri: &str, ok: bool) -> bool {
    let mut links = lock(&LINKS);
    let Some(links) = links.as_mut() else { return false };
    let mut retry = false;
    for link in links.values_mut().filter(|l| l.uri == uri) {
        if ok {
            link.failures = 0;
        } else if link.failures < MAX_RETRIES {
            link.failures += 1;
            // Not in step with the document: the next `sync_saved` after the wait writes it again.
            link.synced = None;
            link.wait = RETRY_WAIT * link.failures;
            retry = true;
        } else {
            link.failures = 0;
        }
    }
    retry
}

// ---------------------------------------------------------------------------------------------
// Documents another app sent (Open with, Share)

static INCOMING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Kotlin copied a document another app sent to `path` (from `uri`).
pub fn incoming(path: &str, uri: &str) {
    let path = PathBuf::from(path);
    link(&path, uri, false);
    lock(&INCOMING).push(path);
    wake();
}

/// The documents to open, emptied.
pub fn take_incoming() -> Vec<PathBuf> {
    std::mem::take(&mut *lock(&INCOMING))
}

// ---------------------------------------------------------------------------------------------
// Keyboard

/// What the input method sent.
#[derive(Debug, Clone, PartialEq)]
pub enum Ime {
    Commit(String),
    Compose(String),
    Finish,
    Delete { before: usize, after: usize },
    Key(i32),
}

static IME: Mutex<Vec<Ime>> = Mutex::new(Vec::new());

/// Queues a message from the input method.
pub fn push_ime(msg: Ime) {
    lock(&IME).push(msg);
    wake();
}

/// The input method's messages, emptied.
pub fn take_ime() -> Vec<Ime> {
    std::mem::take(&mut *lock(&IME))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The queues are process-wide: one test at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn picker_mimes() {
        assert_eq!(mimes_for(&["pdf".into()]), "application/pdf");
        assert_eq!(mimes_for(&["png".into(), "jpg".into(), "jpeg".into()]), "image/png,image/jpeg");
        assert_eq!(mimes_for(&["pdf".into(), "weird".into()]), "*/*");
        assert_eq!(mimes_for(&[]), "*/*");
    }

    #[test]
    fn density_to_scale() {
        assert!((pixels_per_point_for_dpi(420) - 2.625).abs() < 1e-6);
        assert!((pixels_per_point_for_dpi(160) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_saved_copy_goes_back_once() {
        let _serial = lock(&SERIAL);
        let dir = std::env::temp_dir().join(format!("pdfcraft-android-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.pdf");
        std::fs::write(&file, b"one").unwrap();
        link(&file, "content://doc/1", false);
        sync_saved();
        assert!(take_request().is_empty(), "an unchanged copy is not written back");
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&file, b"two").unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
        sync_saved();
        assert_eq!(take_request(), format!("write\tcontent://doc/1\t{}", file.display()));
        sync_saved();
        assert!(take_request().is_empty(), "written back once per change");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_failed_write_back_is_tried_again_a_few_times_then_waits() {
        let _serial = lock(&SERIAL);
        let dir = std::env::temp_dir().join(format!("pdfcraft-android-retry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("r.pdf");
        std::fs::write(&file, b"one").unwrap();
        link(&file, "content://doc/retry", true);
        sync_saved();
        assert!(take_request().starts_with("write\tcontent://doc/retry\t"), "a new save target is written at once");
        for failure in 1..=MAX_RETRIES {
            assert!(write_done("content://doc/retry", false), "failure {failure} queues a retry");
            for _ in 0..RETRY_WAIT * failure {
                sync_saved();
                assert!(take_request().is_empty(), "the retry waits");
            }
            sync_saved();
            assert!(take_request().starts_with("write\tcontent://doc/retry\t"), "retry {failure}");
        }
        assert!(!write_done("content://doc/retry", false), "after the last retry the failure is final");
        for _ in 0..10 {
            sync_saved();
        }
        assert!(take_request().is_empty(), "nothing is written again until the file changes");
        assert!(!write_done("content://doc/other", false), "an unknown document has nothing to retry");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_cancelled_pick_answers_none() {
        let _serial = lock(&SERIAL);
        let mut answer = ask_open(false, &["pdf".into()]);
        let line = take_request();
        let id: u64 = line.split('\t').nth(1).unwrap().parse().unwrap();
        assert!(line.starts_with("open\t") && line.ends_with("\t0\tapplication/pdf"));
        answer_and_poll(id, &mut answer, None);
    }

    fn answer_and_poll(id: u64, answer: &mut Answer, expect: Option<Vec<PathBuf>>) {
        let waker = Waker::noop();
        let mut cx = Context::from_waker(waker);
        assert!(Pin::new(&mut *answer).poll(&mut cx).is_pending());
        answer_paths(id, expect.as_ref());
        assert_eq!(Pin::new(answer).poll(&mut cx), Poll::Ready(expect));
    }

    fn answer_paths(id: u64, paths: Option<&Vec<PathBuf>>) {
        let text = paths.map(|p| p.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n")).unwrap_or_default();
        super::answer(id, &text, "", false);
    }

    #[test]
    fn a_picked_document_answers_its_path() {
        let _serial = lock(&SERIAL);
        let mut answer = ask_open(true, &[]);
        let id: u64 = take_request().split('\t').nth(1).unwrap().parse().unwrap();
        answer_and_poll(id, &mut answer, Some(vec![PathBuf::from("/cache/docs/1/a.pdf")]));
    }
}
