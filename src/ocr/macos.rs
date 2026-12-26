//! Apple's Vision framework.
use crate::engine::{Rendered, Res};
use objc2::AnyThread;
use objc2_foundation::{NSArray, NSData, NSDictionary, NSRange, NSString};
use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel};

fn request() -> objc2::rc::Retained<VNRecognizeTextRequest> {
    let r = VNRecognizeTextRequest::new();
    r.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
    r
}
pub fn languages() -> Vec<(String, String)> {
    let Ok(l) = (unsafe { request().supportedRecognitionLanguagesAndReturnError() }) else { return vec![] };
    let mine = objc2_foundation::NSLocale::preferredLanguages().firstObject().map(|s| s.to_string()).unwrap_or_default();
    let now = objc2_foundation::NSLocale::currentLocale();
    let mut v: Vec<(String, String)> = l.iter().map(|t| (t.to_string(), now.localizedStringForLocaleIdentifier(&t).to_string())).collect();
    v.sort_by_key(|x| x.0.split('-').next() != mine.split('-').next());
    v
}
pub fn max_side() -> i32 { 4000 }

/// Words as (text, x, y, w, h) in fractions of the image.
pub fn read(img: &Rendered, lang: &str) -> Res<Vec<(String, f32, f32, f32, f32)>> {
    objc2::rc::autoreleasepool(|_| {
        let data = NSData::with_bytes(&crate::edit::jpeg(&crate::export::to_rgb(img), 95)?);
        let req = request();
        if !lang.is_empty() { req.setRecognitionLanguages(&NSArray::from_retained_slice(&[NSString::from_str(lang)])); }
        let h = VNImageRequestHandler::initWithData_options(VNImageRequestHandler::alloc(), &data, &NSDictionary::new());
        let as_req: objc2::rc::Retained<VNRequest> = objc2::rc::Retained::into_super(objc2::rc::Retained::into_super(req.clone()));
        h.performRequests_error(&NSArray::from_retained_slice(&[as_req])).map_err(|e| format!("Text recognition failed: {}", e.localizedDescription()))?;
        let mut out = vec![];
        for ob in req.results().iter().flat_map(|r| r.iter()) {
            let Some(best) = ob.topCandidates(1).firstObject() else { continue };
            let text = best.string().to_string();
            // Vision reports lines; ask it where each word sits. NSString counts in UTF-16 units.
            let mut at = 0;
            for w in text.split(' ') {
                let n = w.encode_utf16().count();
                if n > 0 {
                    let r = unsafe { best.boundingBoxForRange_error(NSRange::new(at, n)).map(|b| b.boundingBox()).unwrap_or_else(|_| ob.boundingBox()) };
                    out.push((w.to_string(), r.origin.x as f32, (1. - r.origin.y - r.size.height) as f32, r.size.width as f32, r.size.height as f32));
                }
                at += n + 1;
            }
        }
        Ok(out)
    })
}
