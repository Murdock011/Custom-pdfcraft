# Vendored: rfd 0.17.2

rfd 0.17.2 (https://github.com/PolyMeilex/rfd), MIT, from crates.io.

Patched by Custom PdfCraft for Android:

- `src/backend/android.rs` (new), `src/backend.rs` and `src/lib.rs`: an Android backend. rfd has
  no Android backend and does not compile there. Async file dialogs go to a handler the Android
  host installs (`set_android_handler`), which shows the system file picker and answers with
  local paths; blocking dialogs and message dialogs answer "cancelled". Other platforms are
  unchanged.

Wired in through the root `Cargo.toml` `[patch.crates-io]` table.
