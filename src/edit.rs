//! Changes to pages: annotations, pages themselves, images, text, forms, redaction.
use crate::engine::*;
use crate::ffi::*;
use crate::fonts::{self, Style};
use crate::geom::{Geom, P, R};
use crate::textedit::bounds;
use std::collections::HashMap;
use std::ffi::{CString, c_int, c_void};

/// What to create. Rectangles and points are in page space.
#[derive(Clone, Debug)]
pub struct Spec {
    pub kind: AK, pub color: [u8; 4], pub fill: Option<[u8; 4]>, pub width: f32,
    pub r: R, pub quads: Vec<R>, pub ink: Vec<Vec<P>>, pub text: String, pub style: Style, pub author: String,
}
impl Spec {
    pub fn new(kind: AK, r: R) -> Spec { Spec { kind, color: [0, 0, 0, 255], fill: None, width: 1.5, r, quads: vec![], ink: vec![], text: String::new(), style: Style::default(), author: String::new() } }
    pub fn of(a: &Annot) -> Spec {
        let style = a.tag.strip_prefix("text ").and_then(parse_style).unwrap_or_default();
        Spec { kind: a.kind, color: a.color, fill: a.fill, width: a.width, r: a.r, quads: a.quads.clone(), ink: a.ink.clone(), text: a.text.clone(), style, author: a.author.clone() }
    }
}
fn style_tag(s: &Style) -> String { format!("text {}|{}|{}|{}|{}", s.size, s.bold as u8, s.italic as u8, s.color.map(|c| c.to_string()).join(","), s.family) }
fn parse_style(s: &str) -> Option<Style> {
    let mut p = s.splitn(5, '|');
    let size = p.next()?.parse().ok()?;
    let (bold, italic) = (p.next()? == "1", p.next()? == "1");
    let c: Vec<u8> = p.next()?.split(',').filter_map(|v| v.parse().ok()).collect();
    Some(Style { size, bold, italic, color: c.try_into().ok()?, family: p.next()?.into() })
}
fn set_str(a: H, k: &std::ffi::CStr, v: &str) { unsafe { FPDFAnnot_SetStringValue(a, k.as_ptr(), wide(v).as_ptr()) }; }
fn rectf(r: &R) -> RectF { RectF { left: r.l, top: r.t, right: r.r, bottom: r.b } }
pub const PAD: f32 = 3.;

/// A picture ready to place: JPEGs keep their original compression.
#[derive(Clone)]
pub struct Picture { pub w: u32, pub h: u32, jpeg: Option<Vec<u8>>, bgra: Vec<u8> }
impl Picture {
    pub fn read(bytes: &[u8]) -> Res<Picture> {
        use image::ImageDecoder;
        let e = |e: image::ImageError| format!("That image can't be read: {e}");
        let rd = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
        let is_jpeg = rd.format() == Some(image::ImageFormat::Jpeg);
        let mut dec = rd.into_decoder().map_err(e)?;
        let orient = dec.orientation().map_err(e)?;
        let rgb = matches!(dec.color_type(), image::ColorType::Rgb8 | image::ColorType::L8);
        let mut img = image::DynamicImage::from_decoder(dec).map_err(e)?;
        if is_jpeg && rgb && orient == image::metadata::Orientation::NoTransforms { return Ok(Picture { w: img.width(), h: img.height(), jpeg: Some(bytes.to_vec()), bgra: vec![] }); }
        img.apply_orientation(orient);
        if is_jpeg { return Picture::jpeg_from(&img.to_rgb8()); }
        Ok(Picture::from_rgba(img.to_rgba8()))
    }
    pub fn from_rgba(i: image::RgbaImage) -> Picture {
        let (w, h) = i.dimensions();
        let mut b = i.into_raw();
        for p in b.chunks_exact_mut(4) { p.swap(0, 2); }
        Picture { w, h, jpeg: None, bgra: b }
    }
    pub fn jpeg_from(i: &image::RgbImage) -> Res<Picture> { Ok(Picture { w: i.width(), h: i.height(), jpeg: Some(jpeg(i, 88)?), bgra: vec![] }) }
}
pub fn jpeg(i: &image::RgbImage, q: u8) -> Res<Vec<u8>> {
    let mut v = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut v, q).encode_image(i).map_err(|e| e.to_string())?;
    Ok(v)
}
unsafe extern "C" fn mem_read(p: *mut c_void, pos: u32, buf: *mut u8, n: u32) -> c_int {
    unsafe {
        let v = &*(p as *const Vec<u8>);
        let (a, b) = (pos as usize, pos as usize + n as usize);
        if b > v.len() { return 0; }
        std::ptr::copy_nonoverlapping(v[a..b].as_ptr(), buf, n as usize);
        1
    }
}
/// Parse "1-3, 5" into zero-based page indexes.
pub fn parse_range(s: &str, n: usize) -> Res<Vec<usize>> {
    if s.trim().is_empty() || s.trim().eq_ignore_ascii_case("all") { return Ok((0..n).collect()); }
    let mut v = vec![];
    for part in s.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        let num = |t: &str, d: usize| if t.trim().is_empty() { Ok(d) } else { t.trim().parse::<usize>().map_err(|_| format!("“{part}” isn't a page range. Try 1-3, 5.")) };
        let (a, b) = (num(a, 1)?, num(b, n)?);
        if a < 1 || b > n || a > b { return Err(format!("“{part}” is outside this document (1–{n}).")); }
        v.extend(a - 1..b);
    }
    Ok(v)
}

impl Doc {
    // ---- text and images ------------------------------------------------------------------
    /// Upright (as the reader sees it) text whose top-left corner is at display point `at`.
    pub fn text_box(&mut self, g: &Geom, at: P, width: f32, text: &str, st: &Style) -> Res<(Vec<H>, f32)> {
        let (lead, mut out) = (st.size * 1.2, vec![]);
        let lines = fonts::wrap(text, st, width);
        for (i, l) in lines.iter().enumerate() {
            let x = if fonts::is_rtl(l) { (width - fonts::width(l, st)).max(0.) } else { 0. };
            let o = g.to_page((at.0 + x, at.1 + st.size * 0.93 + lead * i as f32));
            out.extend(self.text_objs(l, st, g.upright(o))?);
        }
        Ok((out, lead * lines.len() as f32))
    }
    fn image_obj(&mut self, pic: &Picture, m: Matrix) -> Res<H> {
        unsafe {
            let o = FPDFPageObj_NewImageObj(self.h);
            let ok = if let Some(j) = &pic.jpeg {
                let mut fa = FileAccess { len: j.len() as u32, get: mem_read, param: j as *const Vec<u8> as *mut c_void };
                FPDFImageObj_LoadJpegFileInline(std::ptr::null_mut(), 0, o, &mut fa)
            } else {
                let b = FPDFBitmap_CreateEx(pic.w as i32, pic.h as i32, 4, pic.bgra.as_ptr() as H, pic.w as i32 * 4);
                let ok = FPDFImageObj_SetBitmap(std::ptr::null_mut(), 0, o, b);
                FPDFBitmap_Destroy(b);
                ok
            };
            if ok == 0 { FPDFPageObj_Destroy(o); return Err("The image couldn't be added.".into()); }
            FPDFPageObj_SetMatrix(o, &m);
            Ok(o)
        }
    }
    /// Matrix that fits a unit-square image into a page-space rectangle, upright on rotated pages.
    fn image_matrix(g: &Geom, r: &R) -> Matrix {
        let (a, b) = (g.to_display((r.l, r.b)), g.to_display((r.r, r.t)));
        let (x0, y1, w, h) = (a.0.min(b.0), a.1.max(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs());
        let u = g.upright(g.to_page((x0, y1)));
        Matrix { a: u[0] * w, b: u[1] * w, c: u[2] * h, d: u[3] * h, e: u[4], f: u[5] }
    }
    pub fn add_image(&mut self, page: usize, r: R, pic: &Picture) -> Res<()> {
        let (g, p) = (self.geom(page)?, self.page(page)?);
        let o = self.image_obj(pic, Self::image_matrix(&g, &r))?;
        unsafe { FPDFPage_InsertObject(p, o) };
        self.commit_page(page)
    }
    pub fn swap_image(&mut self, page: usize, idx: usize, pic: &Picture) -> Res<()> {
        let p = self.page(page)?;
        let mut m = Matrix::default();
        let old = unsafe { FPDFPage_GetObject(p, idx as i32) };
        unsafe { FPDFPageObj_GetMatrix(old, &mut m) };
        let o = self.image_obj(pic, m)?;
        unsafe { FPDFPage_InsertObjectAtIndex(p, o, idx); FPDFPage_RemoveObject(p, old); FPDFPageObj_Destroy(old) };
        self.commit_page(page)
    }
    pub fn add_text(&mut self, page: usize, at: P, width: f32, text: &str, st: &Style) -> Res<()> {
        let (g, p) = (self.geom(page)?, self.page(page)?);
        for o in self.text_box(&g, at, width, text, st)?.0 { unsafe { FPDFPage_InsertObject(p, o) }; }
        self.commit_page(page)
    }

    // ---- annotations ----------------------------------------------------------------------
    pub fn add_annot(&mut self, page: usize, s: &Spec) -> Res<()> { self.add_annot_with(page, s, None) }
    pub fn add_annot_with(&mut self, page: usize, s: &Spec, pic: Option<&Picture>) -> Res<()> {
        let (g, p) = (self.geom(page)?, self.page(page)?);
        let sub = match s.kind { AK::Note => 1, AK::Rect => 5, AK::Oval => 6, AK::Highlight => 9, AK::Underline => 10, AK::Squiggly => 11, AK::Strike => 12, AK::Ink => 15, AK::Text | AK::Stamp => 13, AK::Other => return Err("This kind of comment can't be recreated.".into()) };
        let mut r = s.r;
        let c = s.color.map(|v| v as u32);
        let mut objs: Vec<H> = vec![];
        if s.kind == AK::Text {
            let (a, b) = (g.to_display((r.l, r.b)), g.to_display((r.r, r.t)));
            let (x0, y0, w) = (a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs());
            let (t, h) = self.text_box(&g, (x0 + PAD, y0 + PAD), w - 2. * PAD, &s.text, &s.style)?;
            r = g.rect_to_page((x0, y0), (x0 + w, y0 + h + 2. * PAD));
            if s.fill.is_some() || s.width > 0. { objs.push(rect_obj(&r.grow(-s.width / 2.), s.fill, (s.width > 0.).then_some((s.color, s.width)))); }
            objs.extend(t);
        }
        if s.kind == AK::Stamp && pic.is_none() && s.ink.is_empty() {
            // Rubber stamp: bold text in a rounded frame, fitted to the rectangle.
            let (a, b) = (g.to_display((r.l, r.b)), g.to_display((r.r, r.t)));
            let (x0, y0, w, h) = (a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs());
            let mut st = Style { family: "Arial".into(), bold: true, italic: false, size: h * 0.5, color: s.color };
            let tw = fonts::width(&s.text, &st);
            if tw > w - h * 0.5 { st.size *= (w - h * 0.5).max(4.) / tw; }
            let tw = fonts::width(&s.text, &st);
            objs.push(round_rect(&r.grow(-1.5), h * 0.18, [s.color[0], s.color[1], s.color[2], 24], s.color, 2.));
            objs.extend(self.text_objs(&s.text, &st, g.upright(g.to_page((x0 + (w - tw) / 2., y0 + h / 2. + st.size * 0.35))))?);
        }
        if s.kind == AK::Stamp { for l in s.ink.iter().filter(|l| !l.is_empty()) { objs.push(stroke_obj(l, s.color, s.width)); } }
        if let Some(pic) = pic { objs.push(self.image_obj(pic, Self::image_matrix(&g, &r))?); }
        unsafe {
            let a = FPDFPage_CreateAnnot(p, sub);
            if a.is_null() { return Err("The comment couldn't be added.".into()); }
            FPDFAnnot_SetFlags(a, 4);
            if s.kind == AK::Ink {
                r = s.ink.iter().flatten().map(|q| R::new(*q, *q)).reduce(|a, b| a.union(&b)).unwrap_or(r).grow(s.width + 1.);
                for l in &s.ink { let v: Vec<PointF> = l.iter().map(|q| PointF { x: q.0, y: q.1 }).collect(); FPDFAnnot_AddInkStroke(a, v.as_ptr(), v.len()); }
            }
            if !s.quads.is_empty() { r = s.quads.iter().copied().reduce(|a, b| a.union(&b)).unwrap(); }
            if s.kind == AK::Note { r = R { l: r.l, b: r.t - 20., r: r.l + 20., t: r.t }; }
            FPDFAnnot_SetRect(a, &rectf(&r));
            if !matches!(s.kind, AK::Text | AK::Stamp) {
                FPDFAnnot_SetColor(a, 0, c[0], c[1], c[2], c[3]);
                if let Some(f) = s.fill { FPDFAnnot_SetColor(a, 1, f[0] as u32, f[1] as u32, f[2] as u32, f[3] as u32); }
                FPDFAnnot_SetBorder(a, 0., 0., s.width);
            }
            for q in &s.quads { FPDFAnnot_AppendAttachmentPoints(a, &Quad { x1: q.l, y1: q.t, x2: q.r, y2: q.t, x3: q.l, y3: q.b, x4: q.r, y4: q.b }); }
            if s.kind == AK::Note {
                let k = |v: u8| v as f32 / 255.;
                let ap = format!("1 0 0 1 {} {} cm {} {} {} rg 0.25 0.25 0.25 RG 1 w 1 5 m 1 19 l 19 19 l 19 5 l 10 5 l 6 1 l 6 5 l h B 0.25 0.25 0.25 RG 5 15 m 15 15 l 5 12 m 15 12 l 5 9 m 11 9 l S", r.l, r.b, k(s.color[0]), k(s.color[1]), k(s.color[2]));
                FPDFAnnot_SetAP(a, 0, wide(&ap).as_ptr());
            }
            for o in objs { if FPDFAnnot_AppendObject(a, o) == 0 { FPDFPage_CloseAnnot(a); return Err("The comment couldn't be drawn.".into()); } }
            set_str(a, c"Contents", &s.text);
            if !s.author.is_empty() { set_str(a, c"T", &s.author); }
            if s.kind == AK::Text { set_str(a, c"QuireKind", &style_tag(&s.style)); }
            let f = s.fill.unwrap_or([0; 4]);
            set_str(a, c"QuireStyle", &format!("{} {} {} {} {} {} {} {} {}", c[0], c[1], c[2], c[3], f[0], f[1], f[2], f[3], s.width));
            FPDFPage_CloseAnnot(a);
        }
        Ok(())
    }
    fn with_annot<T>(&mut self, page: usize, idx: usize, f: impl FnOnce(H) -> T) -> Res<T> {
        let p = self.page(page)?;
        let a = unsafe { FPDFPage_GetAnnot(p, idx as i32) };
        if a.is_null() { return Err("That comment no longer exists.".into()); }
        let v = f(a);
        unsafe { FPDFPage_CloseAnnot(a) };
        Ok(v)
    }
    pub fn delete_annot(&mut self, page: usize, idx: usize) -> Res<()> {
        let p = self.page(page)?;
        if unsafe { FPDFPage_RemoveAnnot(p, idx as i32) } == 0 { return Err("That comment no longer exists.".into()); }
        Ok(())
    }
    pub fn set_note(&mut self, page: usize, idx: usize, text: &str) -> Res<()> { self.with_annot(page, idx, |a| set_str(a, c"Contents", text)) }
    /// Replace an annotation with a changed version of itself.
    pub fn redo_annot(&mut self, page: usize, idx: usize, s: &Spec) -> Res<()> { self.add_annot(page, s)?; self.delete_annot(page, idx) }
    pub fn move_annot(&mut self, page: usize, a: &Annot, to: R) -> Res<()> {
        let f = |q: P| (to.l + (q.0 - a.r.l) * to.w() / a.r.w().max(0.01), to.b + (q.1 - a.r.b) * to.h() / a.r.h().max(0.01));
        match a.kind {
            AK::Ink | AK::Rect | AK::Oval => {
                let mut s = Spec::of(a);
                s.r = to;
                for q in s.ink.iter_mut().flatten() { *q = f(*q); }
                self.redo_annot(page, a.idx, &s)
            }
            AK::Text if (to.w() - a.r.w()).abs() > 0.5 || (to.h() - a.r.h()).abs() > 0.5 => { let mut s = Spec::of(a); s.r = to; self.redo_annot(page, a.idx, &s) }
            AK::Highlight | AK::Underline | AK::Strike | AK::Squiggly => Ok(()),
            _ => self.with_annot(page, a.idx, |h| unsafe { FPDFAnnot_SetRect(h, &rectf(&to)); }),
        }
    }
    pub fn add_link(&mut self, page: usize, r: R, uri: &str) -> Res<()> {
        let u = CString::new(uri).map_err(|_| "That address isn't valid.")?;
        let p = self.page(page)?;
        unsafe {
            let a = FPDFPage_CreateAnnot(p, 2);
            FPDFAnnot_SetRect(a, &rectf(&r));
            FPDFAnnot_SetBorder(a, 0., 0., 0.);
            let ok = FPDFAnnot_SetURI(a, u.as_ptr());
            FPDFPage_CloseAnnot(a);
            if ok == 0 { return Err("The link couldn't be added.".into()); }
        }
        Ok(())
    }
    pub fn flatten(&mut self) -> Res<()> {
        for i in 0..self.count() {
            let p = self.page(i)?;
            if unsafe { FPDFPage_Flatten(p, 0) } == 0 { return Err(format!("Page {} couldn't be flattened.", i + 1)); }
            self.close_page(i);
        }
        Ok(())
    }

    // ---- forms ----------------------------------------------------------------------------
    pub fn set_field(&mut self, page: usize, w: &Widget, value: &str) -> Res<()> {
        let p = self.page(page)?;
        let (x, y) = w.r.center();
        unsafe {
            FORM_OnMouseMove(self.form, p, 0, x as f64, y as f64);
            FORM_OnLButtonDown(self.form, p, 0, x as f64, y as f64);
            FORM_OnLButtonUp(self.form, p, 0, x as f64, y as f64);
            match w.kind {
                WK::Text => { FORM_SelectAllText(self.form, p); FORM_ReplaceSelection(self.form, p, wide(value).as_ptr()); }
                WK::Combo | WK::List => match w.options.iter().position(|o| o == value) {
                    Some(i) => { FORM_SetIndexSelected(self.form, p, i as i32, 1); }
                    None => { FORM_SelectAllText(self.form, p); FORM_ReplaceSelection(self.form, p, wide(value).as_ptr()); }
                },
                _ => {}
            }
            FORM_ForceToKillFocus(self.form);
        }
        Ok(())
    }

    // ---- pages ----------------------------------------------------------------------------
    pub fn rotate_pages(&mut self, pages: &[usize], turns: i32) -> Res<()> {
        for &i in pages { let p = self.page(i)?; unsafe { FPDFPage_SetRotation(p, (FPDFPage_GetRotation(p) + turns).rem_euclid(4)) }; }
        Ok(())
    }
    pub fn delete_pages(&mut self, pages: &[usize]) -> Res<()> {
        let mut v = pages.to_vec();
        v.sort(); v.dedup();
        if v.len() >= self.count() { return Err("A PDF needs at least one page, so you can't delete them all.".into()); }
        self.close_pages();
        for i in v.into_iter().rev() { unsafe { FPDFPage_Delete(self.h, i as i32) } }
        Ok(())
    }
    /// Move pages so the first lands at `dest`, counted in the order after they're lifted out.
    pub fn move_pages(&mut self, pages: &[usize], dest: usize) -> Res<()> {
        self.close_pages();
        let v: Vec<c_int> = pages.iter().map(|p| *p as c_int).collect();
        if unsafe { FPDF_MovePages(self.h, v.as_ptr(), v.len() as u32, dest as c_int) } == 0 { return Err("The pages couldn't be moved there.".into()); }
        Ok(())
    }
    pub fn insert_blank(&mut self, at: usize, size: (f32, f32)) -> Res<()> {
        self.close_pages();
        let p = unsafe { FPDFPage_New(self.h, at as i32, size.0 as f64, size.1 as f64) };
        if p.is_null() { return Err("The page couldn't be added.".into()); }
        unsafe { FPDFPage_GenerateContent(p); FPDF_ClosePage(p) };
        Ok(())
    }
    pub fn insert_from(&mut self, at: usize, src: &Doc, pages: &[usize]) -> Res<()> {
        self.close_pages();
        let v: Vec<c_int> = pages.iter().map(|p| *p as c_int).collect();
        if unsafe { FPDF_ImportPagesByIndex(self.h, src.h, v.as_ptr(), v.len() as u32, at as i32) } == 0 { return Err("Those pages couldn't be copied in.".into()); }
        Ok(())
    }
    pub fn duplicate(&mut self, pages: &[usize]) -> Res<()> {
        let copy = Doc::open(self.bytes_unprotected()?, "").map_err(|e| format!("{e:?}"))?;
        let at = pages.iter().max().map_or(0, |m| m + 1);
        self.insert_from(at, &copy, pages)
    }
    pub fn extract(&mut self, pages: &[usize]) -> Res<Doc> {
        self.close_pages();
        let h = unsafe { FPDF_CreateNewDocument() };
        let v: Vec<c_int> = pages.iter().map(|p| *p as c_int).collect();
        if unsafe { FPDF_ImportPagesByIndex(h, self.h, v.as_ptr(), v.len() as u32, 0) } == 0 { unsafe { FPDF_CloseDocument(h) }; return Err("Those pages couldn't be extracted.".into()); }
        unsafe { FPDF_CopyViewerPreferences(h, self.h) };
        Doc::from_handle(h)
    }
    pub fn crop(&mut self, pages: &[usize], r: R) -> Res<()> {
        for &i in pages {
            let b = self.geom(i)?.bx;
            let c = R { l: r.l.max(b.l), b: r.b.max(b.b), r: r.r.min(b.r), t: r.t.min(b.t) };
            if c.w() < 10. || c.h() < 10. { return Err(format!("The crop area leaves nothing of page {}.", i + 1)); }
            let p = self.page(i)?;
            unsafe { FPDFPage_SetCropBox(p, c.l, c.b, c.r, c.t) };
            self.close_page(i);
        }
        Ok(())
    }
    pub fn uncrop(&mut self, pages: &[usize]) -> Res<()> {
        for &i in pages {
            let p = self.page(i)?;
            let (mut l, mut b, mut r, mut t) = (0., 0., 0., 0.);
            unsafe { if FPDFPage_GetMediaBox(p, &mut l, &mut b, &mut r, &mut t) != 0 { FPDFPage_SetCropBox(p, l, b, r, t); } }
            self.close_page(i);
        }
        Ok(())
    }

    // ---- decorations ----------------------------------------------------------------------
    pub fn watermark(&mut self, pages: &[usize], text: &str, st: &Style, degrees: f32, behind: bool) -> Res<()> {
        for &i in pages {
            let (g, p) = (self.geom(i)?, self.page(i)?);
            let (w, h) = g.size();
            let mut st = st.clone();
            let tw = fonts::width(text, &st);
            if st.size <= 0. || tw > w * 1.1 { st.size *= w * 0.9 / tw.max(1.); }
            let tw = fonts::width(text, &st);
            let (s, c) = degrees.to_radians().sin_cos();
            let o = (w / 2. - c * tw / 2. - s * st.size * 0.35, h / 2. + s * tw / 2. - c * st.size * -0.35);
            let u = g.upright(g.to_page(o));
            let m = [u[0] * c + u[2] * s, u[1] * c + u[3] * s, u[2] * c - u[0] * s, u[3] * c - u[1] * s, u[4], u[5]];
            for (k, ob) in self.text_objs(text, &st, m)?.into_iter().enumerate() { unsafe { if behind { FPDFPage_InsertObjectAtIndex(p, ob, k); } else { FPDFPage_InsertObject(p, ob); } } }
            self.commit_page(i)?;
        }
        Ok(())
    }
    /// Six slots: top left/centre/right, bottom left/centre/right. `{page}`, `{pages}`, `{date}`, `{bates}` are filled in.
    pub fn header_footer(&mut self, pages: &[usize], slots: &[String; 6], st: &Style, margin: f32, date: &str, bates: (u64, usize)) -> Res<()> {
        let n = self.count();
        for (k, &i) in pages.iter().enumerate() {
            let (g, p) = (self.geom(i)?, self.page(i)?);
            let (w, h) = g.size();
            for (j, s) in slots.iter().enumerate().filter(|s| !s.1.trim().is_empty()) {
                let t = s.replace("{pages}", &n.to_string()).replace("{page}", &(i + 1).to_string()).replace("{date}", date).replace("{bates}", &format!("{:0w$}", bates.0 + k as u64, w = bates.1));
                let tw = fonts::width(&t, st);
                let x = match j % 3 { 0 => margin, 1 => (w - tw) / 2., _ => w - margin - tw };
                let y = if j < 3 { margin * 0.6 + st.size * 0.8 } else { h - margin * 0.6 };
                for o in self.text_objs(&t, st, g.upright(g.to_page((x, y))))? { unsafe { FPDFPage_InsertObject(p, o) }; }
            }
            self.commit_page(i)?;
        }
        Ok(())
    }
    /// Invisible, selectable text over a scanned page. Words are (text, display-space x, y, w, h).
    pub fn text_layer(&mut self, page: usize, words: &[(String, f32, f32, f32, f32)]) -> Res<()> {
        let (g, p) = (self.geom(page)?, self.page(page)?);
        for (t, x, y, w, h) in words {
            let mut st = Style { size: h.max(2.), ..Default::default() };
            let tw = fonts::width(t, &st);
            if tw <= 0. { continue; }
            let k = w / tw; // stretch to cover the printed word exactly
            st.size = h.max(2.);
            let u = g.upright(g.to_page((*x, y + h * 0.8)));
            for o in self.text_objs(&format!("{t} "), &st, [u[0] * k, u[1] * k, u[2], u[3], u[4], u[5]])? { unsafe { FPDFTextObj_SetTextRenderMode(o, 3); FPDFPage_InsertObject(p, o); } }
        }
        self.commit_page(page)
    }

    // ---- redaction ------------------------------------------------------------------------
    /// Permanently remove everything under `rects`. Content that can't be cut precisely makes the
    /// whole page fall back to a flat image, so nothing hidden survives. Returns true if that happened.
    pub fn redact(&mut self, page: usize, rects: &[R]) -> Res<bool> {
        let p = self.page(page)?;
        let hit = |r: &R| rects.iter().any(|q| q.hits(r));
        let inside = |r: &R| rects.iter().any(|q| q.contains(r));
        let mut flat = false;
        unsafe {
            for i in (0..FPDFPage_GetAnnotCount(p)).rev() {
                let a = FPDFPage_GetAnnot(p, i);
                let r = annot_rect(a);
                FPDFPage_CloseAnnot(a);
                if hit(&r) { FPDFPage_RemoveAnnot(p, i); }
            }
            let mut chars: HashMap<usize, Vec<(char, P, R)>> = HashMap::new();
            let t = self.text_page(page)?;
            for k in 0..FPDFText_CountChars(t).max(0) {
                if FPDFText_IsGenerated(t, k) == 1 { continue; }
                let (mut x, mut y, mut b) = (0., 0., RectF::default());
                FPDFText_GetCharOrigin(t, k, &mut x, &mut y);
                FPDFText_GetLooseCharBox(t, k, &mut b);
                let c = char::from_u32(FPDFText_GetUnicode(t, k)).unwrap_or('\u{fffd}');
                chars.entry(FPDFText_GetTextObject(t, k) as usize).or_default().push((c, (x as f32, y as f32), R::new((b.left, b.bottom), (b.right, b.top))));
            }
            FPDFText_ClosePage(t);
            let all: Vec<H> = (0..FPDFPage_CountObjects(p)).map(|i| FPDFPage_GetObject(p, i)).collect();
            for (i, o) in all.iter().copied().enumerate().rev() {
                let r = bounds(o);
                let kind = FPDFPageObj_GetType(o);
                let cs = chars.get(&(o as usize));
                let gone = |c: &(char, P, R)| rects.iter().any(|q| q.hits(&c.2.grow(-0.08 * c.2.h().min(c.2.w()))));
                if kind == 1 {
                    let Some(cs) = cs else { if hit(&r) { FPDFPage_RemoveObject(p, o); FPDFPageObj_Destroy(o); } continue };
                    if !cs.iter().any(gone) { continue; }
                    // Rebuild the surviving characters, one object per unbroken stretch.
                    let (mut m, mut size, mut c, font) = (Matrix::default(), 0., [0u32; 4], FPDFTextObj_GetFont(o));
                    FPDFPageObj_GetMatrix(o, &mut m);
                    FPDFTextObj_GetFontSize(o, &mut size);
                    let [cr, cg, cb, ca] = &mut c;
                    FPDFPageObj_GetFillColor(o, cr, cg, cb, ca);
                    let mut at = i;
                    for ch in cs.iter().filter(|c| !gone(c) && !c.0.is_whitespace()) {
                        let n = FPDFPageObj_CreateTextObj(self.h, font, size);
                        if n.is_null() || FPDFText_SetText(n, wide(&ch.0.to_string()).as_ptr()) == 0 { flat = true; if !n.is_null() { FPDFPageObj_Destroy(n); } break; }
                        FPDFPageObj_SetMatrix(n, &Matrix { e: ch.1.0, f: ch.1.1, ..m });
                        FPDFPageObj_SetFillColor(n, c[0], c[1], c[2], c[3]);
                        FPDFPage_InsertObjectAtIndex(p, n, at);
                        at += 1;
                    }
                    FPDFPage_RemoveObject(p, o);
                    FPDFPageObj_Destroy(o);
                } else if hit(&r) {
                    if inside(&r) { FPDFPage_RemoveObject(p, o); FPDFPageObj_Destroy(o); }
                    else if kind == 3 || kind == 5 { flat = true; } // partly covered picture or grouped content
                }
            }
            if !flat {
                for q in rects { FPDFPage_InsertObject(p, rect_obj(q, Some([0, 0, 0, 255]), None)); }
                self.commit_page(page)?;
                self.close_page(page);
                let d = self.page_data(page)?;
                flat = d.chars.iter().any(|c| !c.gen_ && !c.c.is_whitespace() && c.r.w() > 0. && { let q = c.r.center(); rects.iter().any(|r| r.has(q)) });
            }
        }
        if flat { self.flatten_to_image(page, rects)?; }
        Ok(flat)
    }
    fn flatten_to_image(&mut self, page: usize, rects: &[R]) -> Res<()> {
        let g = self.geom(page)?;
        // The render must not depend on how the partly rebuilt page looks under the boxes: they're painted solid.
        let img = self.image(page, 220., 5000)?;
        let (w, h) = (img.size[0] as u32, img.size[1] as u32);
        let mut px = image::RgbImage::from_fn(w, h, |x, y| { let c = img.pixels[(y * w + x) as usize]; image::Rgb([c.r(), c.g(), c.b()]) });
        let k = w as f32 / g.size().0;
        for r in rects {
            let (a, b) = (g.to_display((r.l, r.b)), g.to_display((r.r, r.t)));
            for y in ((a.1.min(b.1) * k).floor().max(0.) as u32)..((a.1.max(b.1) * k).ceil().max(0.) as u32).min(h) {
                for x in ((a.0.min(b.0) * k).floor().max(0.) as u32)..((a.0.max(b.0) * k).ceil().max(0.) as u32).min(w) { px.put_pixel(x, y, image::Rgb([0, 0, 0])); }
            }
        }
        let p = self.page(page)?;
        unsafe {
            for i in (0..FPDFPage_GetAnnotCount(p)).rev() { FPDFPage_RemoveAnnot(p, i); }
            for i in (0..FPDFPage_CountObjects(p)).rev() { let o = FPDFPage_GetObject(p, i); FPDFPage_RemoveObject(p, o); FPDFPageObj_Destroy(o); }
        }
        self.add_image(page, g.bx, &Picture::jpeg_from(&px)?)?;
        self.close_page(page);
        Ok(())
    }

    /// New document with one page per image, sized to the picture (at most A4-ish).
    pub fn from_images(pics: &[Picture]) -> Res<Doc> {
        let h = unsafe { FPDF_CreateNewDocument() };
        for (i, p) in pics.iter().enumerate() {
            let k = (842. / p.w.max(p.h) as f32).min(0.75);
            unsafe { let pg = FPDFPage_New(h, i as i32, (p.w as f32 * k) as f64, (p.h as f32 * k) as f64); FPDFPage_GenerateContent(pg); FPDF_ClosePage(pg) };
        }
        let mut d = Doc::from_handle(h)?;
        for (i, p) in pics.iter().enumerate() { let r = d.geom(i)?.bx; d.add_image(i, r, p)?; }
        d.replace_self()?;
        Ok(d)
    }
    /// Commit a freshly built document so its bytes and handle agree.
    pub fn replace_self(&mut self) -> Res<()> { let b = save_handle(self.h, 8)?; self.replace(b) }
    pub fn blank(size: (f32, f32)) -> Res<Doc> {
        let h = unsafe { FPDF_CreateNewDocument() };
        unsafe { let pg = FPDFPage_New(h, 0, size.0 as f64, size.1 as f64); FPDFPage_GenerateContent(pg); FPDF_ClosePage(pg) };
        Doc::from_handle(h)
    }
}

pub fn rect_obj(r: &R, fill: Option<[u8; 4]>, stroke: Option<([u8; 4], f32)>) -> H {
    unsafe {
        let o = FPDFPageObj_CreateNewRect(r.l, r.b, r.w(), r.h());
        paint(o, fill, stroke);
        o
    }
}
unsafe fn paint(o: H, fill: Option<[u8; 4]>, stroke: Option<([u8; 4], f32)>) {
    unsafe {
        if let Some(c) = fill { FPDFPageObj_SetFillColor(o, c[0] as u32, c[1] as u32, c[2] as u32, c[3] as u32); }
        if let Some((c, w)) = stroke { FPDFPageObj_SetStrokeColor(o, c[0] as u32, c[1] as u32, c[2] as u32, c[3] as u32); FPDFPageObj_SetStrokeWidth(o, w); }
        FPDFPath_SetDrawMode(o, if fill.is_some() { 2 } else { 0 }, stroke.is_some() as c_int);
    }
}
fn round_rect(r: &R, k: f32, fill: [u8; 4], stroke: [u8; 4], w: f32) -> H {
    let c = k * 0.45;
    unsafe {
        let o = FPDFPageObj_CreateNewPath(r.l + k, r.b);
        FPDFPath_LineTo(o, r.r - k, r.b);
        FPDFPath_BezierTo(o, r.r - c, r.b, r.r, r.b + c, r.r, r.b + k);
        FPDFPath_LineTo(o, r.r, r.t - k);
        FPDFPath_BezierTo(o, r.r, r.t - c, r.r - c, r.t, r.r - k, r.t);
        FPDFPath_LineTo(o, r.l + k, r.t);
        FPDFPath_BezierTo(o, r.l + c, r.t, r.l, r.t - c, r.l, r.t - k);
        FPDFPath_LineTo(o, r.l, r.b + k);
        FPDFPath_BezierTo(o, r.l, r.b + c, r.l + c, r.b, r.l + k, r.b);
        FPDFPath_Close(o);
        paint(o, Some(fill), Some((stroke, w)));
        o
    }
}
fn stroke_obj(pts: &[P], c: [u8; 4], w: f32) -> H {
    unsafe {
        let o = FPDFPageObj_CreateNewPath(pts[0].0, pts[0].1);
        for q in pts[1..].iter().chain((pts.len() == 1).then(|| &pts[0])) { FPDFPath_LineTo(o, q.0, q.1); }
        FPDFPageObj_SetLineCap(o, 1);
        FPDFPageObj_SetLineJoin(o, 1);
        paint(o, None, Some((c, w)));
        o
    }
}
