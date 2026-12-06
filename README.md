# Custom PdfCraft for Android

> [!WARNING]
> **This project is made entirely by AI.** All of the code, notes and documentation in this
> repository's Android work are written by AI coding agents (Anthropic's Claude models), directed
> by a person who does not write or review the code line by line. It has not had human code
> review or security review. Expect bugs. Do not trust it with documents you can't afford to lose.

> [!IMPORTANT]
> **This is an unofficial, personal fork. It is not made, endorsed or supported by the ArtCraft
> team or by storytold.** It is not the official PdfCraft, and it is not an ArtCraft project.
> Please don't report problems with this fork to the original project.

## Status

**Early work in progress. There is no app to download yet.** The port started on 4 December 2026.
The first build starts on an Android emulator and opens PDFs, with the desktop interface. The
phone layout comes next. Screenshots and a download link will be added here when it runs well on
a phone.

## What this is

**In short: an Android port, with a phone interface, of the PdfCraft engine.**
[PdfCraft](https://github.com/storytold/pdfcraft) is an open-source Rust PDF editor by the
ArtCraft team. Everything that makes it a PDF editor (reading and rendering PDF, annotations and
comments, forms, page organizing, redaction, OCR, digital signatures, export) is the original
PdfCraft engine, unchanged in purpose. This fork adds the Android plumbing to host it as a
**native app** (no WebView): a GameActivity with Kotlin bridges for the keyboard, the system file
picker, sharing, Back and dark mode. It uses the same method as the Custom WordCraft, GridCraft and
DeckCraft Android ports.

The fork keeps the original project's history, so newer PdfCraft versions can be merged in. It is
currently based on PdfCraft **0.23.2**.

## Plan

1. A first build that starts on a 64-bit ARM phone (arm64-v8a).
2. A phone viewer: open PDFs from the system file picker, Open with and Share, then read, zoom,
   search and use bookmarks with touch.
3. Annotation on the phone: highlights, comments, ink and text boxes, with save in place.
4. Later: editing, forms and signing.

The built-in OCR stays. The external Tesseract OCR path, which starts a separate program, is turned
off on Android.

## What this fork adds

- `apps/pdfcraft-android/`: the native Android host (Rust).
- `packaging/android-native/`: the Gradle project, `build-native.sh` and the app icon
  (`icon-source/`).
- `vendor/`: egui, egui-winit, arboard, rfd and craft-platform with small Android patches. Each
  has a `LICENSE-NOTE.md` that lists what changed and why.

## Download

Builds will be on the [Releases page](https://github.com/Murdock011/custom-pdfcraft/releases),
as `custom-pdfcraft-android-arm64.apk`, for 64-bit ARM phones (arm64-v8a) only. This fork ships
Android APKs only, with no desktop builds.

## Building

Needs the Android SDK and NDK 27, `cargo-ndk`, and the Rust Android targets.

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk
sh packaging/android-native/build-native.sh arm64-v8a      # phone
sh packaging/android-native/build-native.sh x86_64         # emulator
```

The debug APK is written to `packaging/android-native/app/build/outputs/apk/debug/`. A release
build of the Rust library takes about 15 to 25 minutes on 4 cores.

## Credit and licence

All of PdfCraft itself, the PDF engine, rendering, file handling and desktop interface, is the
work of the ArtCraft team and the PdfCraft contributors. This fork keeps their licence:
MIT OR Apache-2.0, at your option ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
Asset credits are in [ATTRIBUTION.md](ATTRIBUTION.md). The original project's README is kept
in [docs/UPSTREAM-README.md](docs/UPSTREAM-README.md).

Names, logos and branding of PdfCraft and ArtCraft belong to their owners; their use here only
identifies where the code came from.
