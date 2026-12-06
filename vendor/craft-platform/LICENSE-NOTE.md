# Vendored: craft-platform (storytold/craft-libs rev 9888a58)

craft-platform 0.1.0 from https://github.com/storytold/craft-libs at rev
9888a585552d872ec94734daf064f96a0a25c41e, MIT OR Apache-2.0. Workspace inheritance is resolved to
concrete values (its craft-libs siblings come from the same git rev) so it builds standalone.

Patched by Custom PdfCraft for Android:

- `src/clipboard/offer/android.rs` (new) and `src/clipboard/offer/mod.rs`: on Android a copy is
  arboard's write alone (the in-process clipboard of the vendored arboard) and no other formats
  are on offer. The Wayland/X11 offer code does not build there. Other platforms are unchanged.

Wired in through the root `Cargo.toml` `[patch."https://github.com/storytold/craft-libs"]` table.
Update it together with the craft-libs rev in the root `Cargo.toml`.
