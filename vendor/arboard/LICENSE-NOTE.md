# Vendored: arboard 3.7.0

arboard 3.7.0 (https://github.com/1Password/arboard), MIT OR Apache-2.0, from crates.io.

Patched by Custom PdfCraft for Android:

- `src/platform/android.rs` (new) and `src/platform/mod.rs`, `src/lib.rs`: an in-process text
  clipboard on Android, where arboard has no backend and does not compile. The Android host moves
  text to and from the system clipboard with `android_set_text` and `android_take_text`.
  Other platforms are unchanged.

Wired in through the root `Cargo.toml` `[patch.crates-io]` table.
