//! PdfCraft native Android host. The Android entry point is `android_main`; on other platforms
//! only the platform-independent `bridge` is built (for its tests).

// Off Android the bridge has no callers (only its tests use it), so its items would be dead code.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

#[cfg(target_os = "android")]
mod android;
mod bridge;
#[cfg(target_os = "android")]
mod shell;
