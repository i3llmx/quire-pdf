<img src="assets/logo.svg" width="96" alt="">

# Quire PDF

A fast PDF viewer and editor for Windows, macOS and Android. Free and open source, with no account, no ads and no
tracking. It has no network code at all: your documents stay on your computer.

## What it does

- **Read:** tabs, continuous / single / two-page view, thumbnails, bookmarks, links, search with a results list, night pages, full screen, printing
- **Comment:** highlight, underline, strike through, notes, text boxes, freehand drawing, shapes, arrows, stamps
- **Edit:** change text in place in its original font with paragraph reflow; move, resize, replace or delete images and objects; add text, images and links; crop
- **Pages:** drag to reorder, rotate, delete, duplicate, insert, extract, split, combine PDFs and images
- **Forms:** fill in fields, create text, paragraph, checkbox and dropdown fields, flatten
- **Sign:** draw, type or import a signature and place it anywhere
- **Protect:** AES-256 passwords and permissions, real redaction that deletes the content, hidden-data removal
- **Tools:** text recognition for scans (OCR), smaller files, watermarks, headers, footers, page and Bates numbers, export to Word, images or text
- **Safety net:** unlimited undo within memory limits, crash recovery, saves that can't leave a half-written file

## Known limits

- Signatures are visual. Certificate-based (cryptographic) signing isn't supported yet.
- Existing right-to-left text (Arabic, Hebrew) can be moved, deleted or commented on, but editing it in place is unreliable. Adding new right-to-left text works.
- Text inside grouped objects can't be edited in place, only moved or deleted with its group.
- Word export keeps text, basic styling and pictures, not exact page layout. Tables become paragraphs.
- On macOS, printing uses the system print panel and typed signatures use a Mac font.
- The Android app covers the everyday tools. It has no text recognition, stamps, shapes, form designer or crop yet.
- No document comparison, form scripts, audio, video or 3D.

## Install

Get the file for your device from the [latest release](https://github.com/i3llmx/quire-pdf/releases/latest). None of them are signed
with a paid developer certificate, so each system asks you to confirm the first time.

**Windows 10 and 11:** run `QuirePDF-Setup.exe`. It installs for your user only, without administrator rights. If SmartScreen
warns, choose **More info › Run anyway**. To make it your default, choose that option on the last page, then click **Set default** in the
Windows Settings page it opens.

**macOS 12 or newer (Apple silicon and Intel):** open `QuirePDF.dmg` and drag Quire PDF to Applications. The first time you open it,
macOS says it can't check the app: go to **System Settings › Privacy & Security** and click **Open Anyway**. To make it your default,
use **File › Make Quire the default PDF app**.

**Android 8 or newer:** open `QuirePDF.apk` on the phone and allow installing from that app when asked. To make it your default, open any PDF
and choose Quire, then **Always**. The app has no internet permission.

## Build it yourself

Install [Rust](https://rustup.rs), then in PowerShell:

    .\build.ps1

That downloads the matching PDFium build and puts the app in `dist\app`. With
[Inno Setup](https://jrsoftware.org/isinfo.php) installed it also builds the installer. Run the tests with:

    $env:QUIRE_PDFIUM = "$pwd\vendor\pdfium\bin\pdfium.dll"; cargo test

**macOS:** `bash packaging/mac.sh` on a Mac makes `dist/QuirePDF.dmg`.

**Android:** `bash android/build-native.sh`, then `gradle -p android assembleRelease`. This needs the Android SDK and NDK, Java 17 and
[cargo-ndk](https://github.com/bbqsrc/cargo-ndk).

## How it's put together

| File | Role |
| --- | --- |
| `src/engine.rs` | The one thread that owns PDFium: open, render, search, undo, save |
| `src/textedit.rs`, `src/edit.rs` | Paragraph editing; comments, pages, images, forms, redaction |
| `src/structure.rs` | Passwords, properties, bookmarks, new fields, compression |
| `src/view.rs`, `src/panels.rs`, `src/dialogs.rs`, `src/app.rs` | The interface (egui) |
| `src/fonts.rs`, `src/ocr/`, `src/print/`, `src/shell/` | Installed fonts, OCR, printing and integration, per system |
| `mobile/` | The same engine behind a small JSON interface |
| `android/` | The Android app (Kotlin) |

The interface never calls PDFium. It sends jobs to the engine thread and keeps painting, which is why scrolling stays smooth.

## Licence

[MIT](LICENSE). Use it, change it, share it, sell it. Bundled components keep their own permissive
licences, listed in `THIRD-PARTY-NOTICES.txt`.
