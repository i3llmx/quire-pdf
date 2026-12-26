//! Getting content out: Word, plain text, images.
use crate::engine::{Doc, Rendered, Res};
use crate::ffi::*;
use crate::textedit::Kind;
use std::io::Write;

pub fn to_rgb(r: &Rendered) -> image::RgbImage {
    image::RgbImage::from_raw(r.size[0] as u32, r.size[1] as u32, r.pixels.iter().flat_map(|c| [c.r(), c.g(), c.b()]).collect()).unwrap()
}
fn xml(s: &str) -> String { s.chars().filter(|c| !c.is_control()).collect::<String>().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;") }

impl Doc {
    pub fn text(&mut self, page: usize) -> Res<String> { Ok(self.page_data(page)?.chars.iter().map(|c| c.c).filter(|c| *c != '\r').collect()) }
    /// PNG of an image object as it appears on the page.
    pub fn picture_png(&mut self, page: usize, idx: usize) -> Res<Vec<u8>> {
        let p = self.page(page)?;
        unsafe {
            let o = FPDFPage_GetObject(p, idx as i32);
            let mut b = FPDFImageObj_GetBitmap(o);
            if b.is_null() { b = FPDFImageObj_GetRenderedBitmap(self.h, p, o); }
            if b.is_null() { return Err("That image can't be copied out.".into()); }
            let (w, h, st, f) = (FPDFBitmap_GetWidth(b) as usize, FPDFBitmap_GetHeight(b) as usize, FPDFBitmap_GetStride(b) as usize, FPDFBitmap_GetFormat(b));
            let src = std::slice::from_raw_parts(FPDFBitmap_GetBuffer(b) as *const u8, st * h);
            let n = match f { 1 => 1, 2 => 3, _ => 4 };
            let mut out = Vec::with_capacity(w * h * 4);
            for y in 0..h { for px in src[y * st..y * st + w * n].chunks_exact(n) { out.extend(match f { 1 => [px[0], px[0], px[0], 255], 4 | 5 => [px[2], px[1], px[0], px[3]], _ => [px[2], px[1], px[0], 255] }); } }
            FPDFBitmap_Destroy(b);
            let mut v = std::io::Cursor::new(vec![]);
            image::RgbaImage::from_raw(w as u32, h as u32, out).ok_or("bad image")?.write_to(&mut v, image::ImageFormat::Png).map_err(|e| e.to_string())?;
            Ok(v.into_inner())
        }
    }
    /// Word document with the text (font, size, colour, weight) and pictures, in reading order.
    pub fn docx(&mut self, mut progress: impl FnMut(usize, usize)) -> Res<Vec<u8>> {
        let (mut body, mut pics): (String, Vec<Vec<u8>>) = (String::new(), vec![]);
        let n = self.count();
        for pg in 0..n {
            progress(pg, n);
            let g = self.geom(pg)?;
            let it = self.items(pg)?;
            let mut imgs: Vec<_> = it.items.iter().filter(|i| i.kind == Kind::Image && i.r.w() > 8. && i.r.h() > 8.).collect();
            let top = |r: &crate::geom::R| { let (a, b) = (g.to_display((r.l, r.b)), g.to_display((r.r, r.t))); a.1.min(b.1) };
            imgs.sort_by(|a, b| top(&a.r).total_cmp(&top(&b.r)));
            let mut imgs = imgs.into_iter().peekable();
            let mut put = |d: &mut Doc, i: &crate::textedit::Item, body: &mut String| {
                let Ok(png) = d.picture_png(pg, i.objs[0]) else { return };
                pics.push(png);
                let (k, mw) = (pics.len(), 468f32);
                let s = (mw / i.r.w()).min(1.);
                let (cx, cy) = ((i.r.w() * s * 12700.) as i64, (i.r.h() * s * 12700.) as i64);
                *body += &format!(r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{k}" name="Picture {k}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{k}" name="Picture {k}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId{k}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#);
            };
            for b in &it.blocks {
                while let Some(i) = imgs.next_if(|i| top(&i.r) < top(&b.r)) { put(self, i, &mut body); }
                let s = &b.style;
                let props = format!(r#"<w:rPr><w:rFonts w:ascii="{0}" w:hAnsi="{0}" w:cs="{0}"/>{1}{2}<w:color w:val="{3:02X}{4:02X}{5:02X}"/><w:sz w:val="{6}"/></w:rPr>"#, xml(&s.family), if s.bold { "<w:b/>" } else { "" }, if s.italic { "<w:i/>" } else { "" }, s.color[0], s.color[1], s.color[2], (s.size * 2.).round() as i32);
                let runs: Vec<String> = b.text.split('\n').map(|l| format!(r#"<w:r>{props}<w:t xml:space="preserve">{}</w:t></w:r>"#, xml(l))).collect();
                body += &format!(r#"<w:p><w:pPr><w:spacing w:after="{}"/></w:pPr>{}</w:p>"#, (s.size * 8.) as i32, runs.join("<w:r><w:br/></w:r>"));
            }
            for i in imgs { put(self, i, &mut body); }
            if pg + 1 < n { body += r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#; }
        }
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        let o = zip::write::SimpleFileOptions::default();
        let mut add = |name: &str, data: &[u8]| -> Res<()> { z.start_file(name, o).map_err(|e| e.to_string())?; z.write_all(data).map_err(|e| e.to_string()) };
        add("[Content_Types].xml", br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#)?;
        add("_rels/.rels", br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#)?;
        let rels: String = (1..=pics.len()).map(|k| format!(r#"<Relationship Id="rId{k}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image{k}.png"/>"#)).collect();
        add("word/_rels/document.xml.rels", format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#).as_bytes())?;
        add("word/document.xml", format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>{body}<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr></w:body></w:document>"#).as_bytes())?;
        for (k, p) in pics.iter().enumerate() { add(&format!("word/media/image{}.png", k + 1), p)?; }
        Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
    }
}
