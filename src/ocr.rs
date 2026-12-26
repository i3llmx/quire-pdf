//! Text recognition with the engine built into Windows. Nothing leaves the computer.
use crate::engine::{Rendered, Res};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;

pub fn languages() -> Vec<(String, String)> {
    let Ok(l) = OcrEngine::AvailableRecognizerLanguages() else { return vec![] };
    // The user's own Windows language first; it's the likeliest language of their scans.
    let mine = OcrEngine::TryCreateFromUserProfileLanguages().and_then(|e| e.RecognizerLanguage()).and_then(|l| l.LanguageTag()).map(|t| t.to_string_lossy()).unwrap_or_default();
    let mut v: Vec<(String, String)> = l.into_iter().filter_map(|l| Some((l.LanguageTag().ok()?.to_string_lossy(), l.DisplayName().ok()?.to_string_lossy()))).collect();
    v.sort_by_key(|x| x.0 != mine);
    v
}
pub fn max_side() -> i32 { OcrEngine::MaxImageDimension().unwrap_or(2600) as i32 }

/// Words as (text, x, y, w, h) in fractions of the image.
pub fn read(img: &Rendered, lang: &str) -> Res<Vec<(String, f32, f32, f32, f32)>> {
    let e = |e: windows::core::Error| format!("Text recognition failed: {}", e.message());
    let eng = if lang.is_empty() { OcrEngine::TryCreateFromUserProfileLanguages() } else {
        windows::Globalization::Language::CreateLanguage(&lang.into()).and_then(|l| OcrEngine::TryCreateFromLanguage(&l))
    }.map_err(|_| "Windows has no text recognition for this language. Add it in Settings › Time & language › Language.".to_string())?;
    let (w, h) = (img.size[0], img.size[1]);
    let mut b = Vec::with_capacity(w * h * 4);
    for p in &img.pixels { b.extend_from_slice(&[p.b(), p.g(), p.r(), 255]); }
    let bmp = CryptographicBuffer::CreateFromByteArray(&b).and_then(|b| SoftwareBitmap::CreateCopyFromBuffer(&b, BitmapPixelFormat::Bgra8, w as i32, h as i32)).map_err(e)?;
    let r = eng.RecognizeAsync(&bmp).and_then(|a| a.join()).map_err(e)?;
    let mut out = vec![];
    for l in r.Lines().map_err(e)? {
        for wd in l.Words().map_err(e)? {
            let (t, q) = (wd.Text().map_err(e)?.to_string_lossy(), wd.BoundingRect().map_err(e)?);
            out.push((t, q.X / w as f32, q.Y / h as f32, q.Width / w as f32, q.Height / h as f32));
        }
    }
    Ok(out)
}
