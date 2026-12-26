<img src="assets/logo.svg" width="96" alt="">

# Quire PDF

A fast PDF viewer and editor for Windows. Free and open source, with no account, no ads and no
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
- No document comparison, form scripts, audio, video or 3D.

## Install

Download `QuirePDF-Setup.exe` from the [latest release](https://github.com/i3llmx/quire-pdf/releases/latest) and run it. It installs for your user only, without administrator rights. To make it your
default, choose that option on the last page, then click **Set default** in the Windows Settings page it opens.

The installer isn't code-signed, so Windows SmartScreen may warn about it. Choose **More info › Run anyway**, or build it yourself.

## Build it yourself

Install [Rust](https://rustup.rs), then in PowerShell:

    .\build.ps1

That downloads the matching PDFium build and puts the app in `dist\app`. With
[Inno Setup](https://jrsoftware.org/isinfo.php) installed it also builds the installer. Run the tests with:

    $env:QUIRE_PDFIUM = "$pwd\vendor\pdfium\bin\pdfium.dll"; cargo test

## How it's put together

| File | Role |
| --- | --- |
| `src/engine.rs` | The one thread that owns PDFium: open, render, search, undo, save |
| `src/textedit.rs`, `src/edit.rs` | Paragraph editing; comments, pages, images, forms, redaction |
| `src/structure.rs` | Passwords, properties, bookmarks, new fields, compression |
| `src/view.rs`, `src/panels.rs`, `src/dialogs.rs`, `src/app.rs` | The interface (egui) |
| `src/fonts.rs`, `src/ocr.rs`, `src/print.rs`, `src/shell.rs` | Windows fonts, OCR, printing, integration |

The interface never calls PDFium. It sends jobs to the engine thread and keeps painting, which is why scrolling stays smooth.

## Licence

[MIT](LICENSE). Use it, change it, share it, sell it. Bundled components keep their own permissive
licences, listed in `THIRD-PARTY-NOTICES.txt`.
