//! Whole-file work done on the PDF's object tree: passwords, properties, bookmarks, new form
//! fields, compression, and scrubbing removed content out of the file.
use crate::engine::{Doc, Res};
use crate::geom::R;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

fn e<E: std::fmt::Display>(e: E) -> String { format!("This document's structure couldn't be edited: {e}") }
fn pdf_str(s: &str) -> Object {
    if s.is_ascii() { return Object::string_literal(s); }
    let mut b = vec![0xfe, 0xff];
    b.extend(s.encode_utf16().flat_map(|u| u.to_be_bytes()));
    Object::String(b, lopdf::StringFormat::Hexadecimal)
}
fn write(mut d: Document) -> Res<Vec<u8>> { let mut v = vec![]; d.save_to(&mut v).map_err(e)?; Ok(v) }

#[derive(Clone, Debug, PartialEq)]
pub enum FieldKind { Text, Multiline, Check, Combo(Vec<String>) }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Squeeze { Light, Balanced, Small }

impl Doc {
    pub fn tree(&mut self, f: impl FnOnce(&mut Document) -> Res<()>) -> Res<()> {
        if self.encrypted() { return Err("This file is password-protected. Remove the password first (Protect › Remove password), then add it back afterwards.".into()); }
        let b = self.bytes_unprotected()?;
        let mut d = Document::load_mem(&b).map_err(e)?;
        f(&mut d)?;
        self.replace(write(d)?)
    }
    pub fn protect(&mut self, user: &str, owner: &str, print: bool, copy: bool, modify: bool) -> Res<()> {
        use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
        use lopdf::{EncryptionState, EncryptionVersion, Permissions};
        let b = self.bytes_unprotected()?;
        let mut d = Document::load_mem(&b).map_err(e)?;
        if d.trailer.get(b"ID").is_err() {
            let mut id = [0u8; 16];
            getrandom::fill(&mut id).map_err(e)?;
            let o = Object::String(id.to_vec(), lopdf::StringFormat::Hexadecimal);
            d.trailer.set("ID", vec![o.clone(), o]);
        }
        let mut key = [0u8; 32];
        getrandom::fill(&mut key).map_err(e)?;
        let mut p = Permissions::COPYABLE_FOR_ACCESSIBILITY;
        if print { p |= Permissions::PRINTABLE | Permissions::PRINTABLE_IN_HIGH_QUALITY; }
        if copy { p |= Permissions::COPYABLE; }
        if modify { p |= Permissions::MODIFIABLE | Permissions::ANNOTABLE | Permissions::FILLABLE | Permissions::ASSEMBLABLE; }
        let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
        let owner = if owner.is_empty() { user } else { owner };
        let v = EncryptionVersion::V5 {
            encrypt_metadata: true, crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]), file_encryption_key: &key,
            stream_filter: b"StdCF".to_vec(), string_filter: b"StdCF".to_vec(), owner_password: owner, user_password: user, permissions: p,
        };
        d.encrypt(&EncryptionState::try_from(v).map_err(e)?).map_err(e)?;
        let out = write(d)?;
        self.password = owner.into();
        self.replace(out)
    }
    pub fn unprotect(&mut self) -> Res<()> { let b = self.bytes_unprotected()?; self.password.clear(); self.replace(b) }

    pub fn set_meta(&mut self, vals: &[(&str, String)]) -> Res<()> {
        self.tree(|d| {
            let id = match d.trailer.get(b"Info").and_then(Object::as_reference) { Ok(i) if d.get_dictionary(i).is_ok() => i, _ => { let i = d.add_object(Dictionary::new()); d.trailer.set("Info", i); i } };
            let info = d.get_dictionary_mut(id).map_err(e)?;
            for (k, v) in vals { if v.is_empty() { info.remove(k.as_bytes()); } else { info.set(*k, pdf_str(v)); } }
            d.catalog_mut().map_err(e)?.remove(b"Metadata"); // stale XMP would contradict the new values
            Ok(())
        })
    }
    /// Remove author, dates, history, embedded thumbnails and other hidden data.
    pub fn strip_hidden(&mut self) -> Res<()> { self.tree(|d| { d.trailer.remove(b"Info"); scrub(d); Ok(()) }) }
    /// After redaction: make sure no unreferenced or duplicate copy of the removed content stays in the file.
    pub fn scrub_removed(&mut self) -> Res<()> { self.tree(|d| { scrub(d); Ok(()) }) }

    /// Bookmark edits. `path` walks the outline by position.
    pub fn add_mark(&mut self, title: &str, page: usize, top: f32) -> Res<()> {
        self.tree(|d| {
            let pg = *d.get_pages().get(&(page as u32 + 1)).ok_or("That page doesn't exist.")?;
            let root = match d.catalog().map_err(e)?.get(b"Outlines").and_then(Object::as_reference) { Ok(r) if d.get_dictionary(r).is_ok() => r, _ => { let r = d.add_object(dictionary! { "Type" => "Outlines", "Count" => 0 }); d.catalog_mut().map_err(e)?.set("Outlines", r); r } };
            let last = d.get_dictionary(root).map_err(e)?.get(b"Last").and_then(Object::as_reference).ok();
            let mut it = dictionary! { "Title" => pdf_str(title), "Parent" => root, "Dest" => vec![pg.into(), "XYZ".into(), Object::Null, top.into(), Object::Null] };
            if let Some(l) = last { it.set("Prev", l); }
            let id = d.add_object(it);
            if let Some(l) = last { d.get_dictionary_mut(l).map_err(e)?.set("Next", id); }
            let r = d.get_dictionary_mut(root).map_err(e)?;
            if last.is_none() { r.set("First", id); }
            r.set("Last", id);
            let n = r.get(b"Count").and_then(Object::as_i64).unwrap_or(0);
            r.set("Count", n.max(0) + 1);
            Ok(())
        })
    }
    pub fn change_mark(&mut self, path: &[usize], rename: Option<&str>) -> Res<()> {
        self.tree(|d| {
            let mut cur = d.catalog().map_err(e)?.get(b"Outlines").and_then(Object::as_reference).map_err(e)?;
            for n in path {
                cur = d.get_dictionary(cur).map_err(e)?.get(b"First").and_then(Object::as_reference).map_err(e)?;
                for _ in 0..*n { cur = d.get_dictionary(cur).map_err(e)?.get(b"Next").and_then(Object::as_reference).map_err(e)?; }
            }
            if let Some(t) = rename { d.get_dictionary_mut(cur).map_err(e)?.set("Title", pdf_str(t)); return Ok(()); }
            let it = d.get_dictionary(cur).map_err(e)?.clone();
            let r = |k: &[u8]| it.get(k).and_then(Object::as_reference).ok();
            let (prev, next, parent) = (r(b"Prev"), r(b"Next"), r(b"Parent").ok_or("The bookmark list is damaged.")?);
            let mut link = |at: ObjectId, k: &str, v: Option<ObjectId>| -> Res<()> { let x = d.get_dictionary_mut(at).map_err(e)?; match v { Some(v) => x.set(k, v), None => { x.remove(k.as_bytes()); } } Ok(()) };
            match prev { Some(p) => link(p, "Next", next)?, None => link(parent, "First", next)? }
            match next { Some(n) => link(n, "Prev", prev)?, None => link(parent, "Last", prev)? }
            let p = d.get_dictionary_mut(parent).map_err(e)?;
            let n = p.get(b"Count").and_then(Object::as_i64).unwrap_or(1);
            p.set("Count", if n > 0 { n - 1 } else { (n + 1).min(0) });
            Ok(())
        })
    }

    pub fn add_field(&mut self, page: usize, r: R, name: &str, kind: &FieldKind) -> Res<()> {
        self.tree(|d| {
            let pg = *d.get_pages().get(&(page as u32 + 1)).ok_or("That page doesn't exist.")?;
            let helv = d.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
            let form = match d.catalog().map_err(e)?.get(b"AcroForm").cloned() {
                Ok(Object::Reference(i)) => i,
                Ok(Object::Dictionary(x)) => { let i = d.add_object(x); d.catalog_mut().map_err(e)?.set("AcroForm", i); i }
                _ => { let i = d.add_object(dictionary! { "Fields" => Vec::<Object>::new() }); d.catalog_mut().map_err(e)?.set("AcroForm", i); i }
            };
            let (w, h) = (r.w(), r.h());
            let mk = dictionary! { "BC" => vec![0.45.into(), 0.5.into(), 0.6.into()], "BG" => vec![1.into(), 1.into(), 1.into()] };
            let frame = format!("1 g 0 0 {w} {h} re f 0.45 0.5 0.6 RG 1 w 0.5 0.5 {} {} re S", w - 1., h - 1.);
            let ap = |d: &mut Document, body: String| d.add_object(Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), w.into(), h.into()], "Resources" => dictionary! { "Font" => dictionary! { "Helv" => helv } } }, body.into_bytes()));
            let mut f = dictionary! {
                "Type" => "Annot", "Subtype" => "Widget", "Rect" => vec![r.l.into(), r.b.into(), r.r.into(), r.t.into()],
                "T" => pdf_str(name), "F" => 4, "P" => pg, "MK" => mk, "DA" => Object::string_literal("/Helv 0 Tf 0 g"),
            };
            match kind {
                FieldKind::Check => {
                    let (x, y) = (w, h);
                    let on = ap(d, format!("{frame} 0.1 0.1 0.1 RG {} w {} {} m {} {} l {} {} l S", (h * 0.12).max(1.2), x * 0.22, y * 0.52, x * 0.43, y * 0.28, x * 0.8, y * 0.76));
                    let off = ap(d, frame);
                    f.set("FT", "Btn"); f.set("V", "Off"); f.set("AS", "Off");
                    f.set("AP", dictionary! { "N" => dictionary! { "Yes" => on, "Off" => off } });
                }
                k => {
                    let a = ap(d, frame);
                    f.set("AP", dictionary! { "N" => a });
                    match k {
                        FieldKind::Combo(o) => { f.set("FT", "Ch"); f.set("Ff", 1 << 17); f.set("Opt", o.iter().map(|s| pdf_str(s)).collect::<Vec<_>>()); }
                        k => { f.set("FT", "Tx"); f.set("DA", Object::string_literal(if *k == FieldKind::Multiline { "/Helv 11 Tf 0 g" } else { "/Helv 0 Tf 0 g" })); if *k == FieldKind::Multiline { f.set("Ff", 1 << 12); } }
                    }
                }
            }
            let id = d.add_object(f);
            // Page annotations may be inline or a shared array.
            match d.get_dictionary(pg).map_err(e)?.get(b"Annots").cloned() {
                Ok(Object::Reference(a)) => d.get_object_mut(a).and_then(Object::as_array_mut).map_err(e)?.push(id.into()),
                Ok(Object::Array(mut a)) => { a.push(id.into()); d.get_dictionary_mut(pg).map_err(e)?.set("Annots", a); }
                _ => d.get_dictionary_mut(pg).map_err(e)?.set("Annots", vec![id.into()]),
            }
            let fd = d.get_dictionary(form).map_err(e)?.clone();
            match fd.get(b"Fields").cloned() {
                Ok(Object::Reference(a)) => d.get_object_mut(a).and_then(Object::as_array_mut).map_err(e)?.push(id.into()),
                Ok(Object::Array(mut a)) => { a.push(id.into()); d.get_dictionary_mut(form).map_err(e)?.set("Fields", a); }
                _ => d.get_dictionary_mut(form).map_err(e)?.set("Fields", vec![id.into()]),
            }
            let mut dr = fd.get_deref(b"DR", d).and_then(Object::as_dict).cloned().unwrap_or_default();
            let mut fonts = dr.get_deref(b"Font", d).and_then(Object::as_dict).cloned().unwrap_or_default();
            if !fonts.has(b"Helv") { fonts.set("Helv", helv); }
            dr.set("Font", fonts);
            let fm = d.get_dictionary_mut(form).map_err(e)?;
            fm.set("DR", dr);
            if !fm.has(b"DA") { fm.set("DA", Object::string_literal("/Helv 0 Tf 0 g")); }
            Ok(())
        })
    }

    /// Shrink the file: resample large pictures, pack objects, drop leftovers.
    pub fn compress(&mut self, how: Squeeze) -> Res<Vec<u8>> {
        if self.encrypted() { return Err("Remove the password before reducing the file size.".into()); }
        let b = self.bytes_unprotected()?;
        let before = b.len();
        let mut d = Document::load_mem(&b).map_err(e)?;
        d.prune_objects();
        let (side, q) = match how { Squeeze::Light => (3200, 85), Squeeze::Balanced => (1700, 72), Squeeze::Small => (1100, 55) };
        let ids: Vec<ObjectId> = d.objects.iter().filter(|(_, o)| o.as_stream().is_ok_and(|s| s.dict.get(b"Subtype").and_then(Object::as_name).is_ok_and(|n| n == b"Image"))).map(|(i, _)| *i).collect();
        for id in ids { if let Some(s) = shrink(&d, id, side, q) { d.objects.insert(id, s.into()); } }
        d.compress();
        let mut out = vec![];
        d.save_modern(&mut out).map_err(e)?;
        // Never hand back something bigger or unreadable.
        let ok = Doc::open(out.clone(), "").is_ok_and(|n| n.count() == self.count());
        Ok(if ok && out.len() < before { out } else { b })
    }
}

fn shrink(d: &Document, id: ObjectId, side: u32, q: u8) -> Option<Stream> {
    let s = d.get_object(id).ok()?.as_stream().ok()?;
    if s.dict.has(b"Decode") || s.dict.get(b"ImageMask").and_then(Object::as_bool).unwrap_or(false) || s.content.len() < 20_000 { return None; }
    let num = |k: &[u8]| s.dict.get_deref(k, d).and_then(Object::as_i64).ok();
    let (w, h) = (num(b"Width")? as u32, num(b"Height")? as u32);
    if num(b"BitsPerComponent")? != 8 { return None; }
    let gray = match s.dict.get_deref(b"ColorSpace", d).ok()? {
        Object::Name(n) if n == b"DeviceGray" => true, Object::Name(n) if n == b"DeviceRGB" => false,
        Object::Array(a) if a.first()?.as_name().ok()? == b"ICCBased" => { let st = d.get_object(a.get(1)?.as_reference().ok()?).ok()?.as_stream().ok()?; match st.dict.get(b"N").and_then(Object::as_i64).ok()? { 1 => true, 3 => false, _ => return None } }
        Object::Array(a) if a.first()?.as_name().ok()? == b"CalRGB" => false,
        _ => return None,
    };
    let filters = s.filters().ok()?;
    let img = match filters.as_slice() {
        [f] if *f == b"DCTDecode" => image::load_from_memory_with_format(&s.content, image::ImageFormat::Jpeg).ok()?,
        [f] if *f == b"FlateDecode" => {
            let raw = s.decompressed_content().ok()?;
            if gray { image::DynamicImage::ImageLuma8(image::GrayImage::from_raw(w, h, raw)?) } else { image::DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, raw)?) }
        }
        _ => return None,
    };
    let img = if img.width().max(img.height()) > side { img.resize(side, side, image::imageops::FilterType::Lanczos3) } else { img };
    let mut out = vec![];
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q);
    if gray { img.to_luma8().write_with_encoder(enc).ok()? } else { img.to_rgb8().write_with_encoder(enc).ok()? }
    if out.len() * 10 > s.content.len() * 9 { return None; }
    let mut dict = s.dict.clone();
    dict.set("Filter", "DCTDecode");
    dict.remove(b"DecodeParms");
    dict.set("Width", img.width() as i64);
    dict.set("Height", img.height() as i64);
    dict.set("ColorSpace", if gray { "DeviceGray" } else { "DeviceRGB" });
    Some(Stream::new(dict, out).with_compression(false))
}

fn scrub(d: &mut Document) {
    // Form fields whose only appearance was deleted still hold their value: drop them.
    let mut shown: HashSet<ObjectId> = HashSet::new();
    let pages: Vec<ObjectId> = d.page_iter().collect();
    for p in &pages {
        if let Ok(a) = d.get_dictionary(*p).and_then(|x| x.get_deref(b"Annots", d)).and_then(Object::as_array) { shown.extend(a.iter().filter_map(|o| o.as_reference().ok())); }
    }
    fn alive(d: &mut Document, id: ObjectId, shown: &HashSet<ObjectId>, depth: u32) -> bool {
        let Ok(x) = d.get_dictionary(id) else { return false };
        let kids: Vec<ObjectId> = x.get_deref(b"Kids", d).and_then(Object::as_array).map(|a| a.iter().filter_map(|o| o.as_reference().ok()).collect()).unwrap_or_default();
        if kids.is_empty() || depth > 30 { return shown.contains(&id); }
        let keep: Vec<Object> = kids.into_iter().filter(|k| alive(d, *k, shown, depth + 1)).map(Object::Reference).collect();
        let any = !keep.is_empty();
        if let Ok(x) = d.get_dictionary_mut(id) { x.set("Kids", keep); }
        any
    }
    let form = d.catalog().ok().and_then(|c| c.get_deref(b"AcroForm", d).ok()).and_then(|o| o.as_dict().ok()).cloned();
    if let Some(mut f) = form {
        let ids: Vec<ObjectId> = f.get_deref(b"Fields", d).and_then(Object::as_array).map(|a| a.iter().filter_map(|o| o.as_reference().ok()).collect()).unwrap_or_default();
        let keep: Vec<Object> = ids.into_iter().filter(|i| alive(d, *i, &shown, 0)).map(Object::Reference).collect();
        f.set("Fields", keep);
        f.remove(b"XFA");
        if let Ok(c) = d.catalog_mut() { c.set("AcroForm", f); }
    }
    if let Ok(c) = d.catalog_mut() { for k in [&b"Metadata"[..], b"StructTreeRoot", b"MarkInfo", b"PieceInfo"] { c.remove(k); } }
    for p in pages { if let Ok(x) = d.get_dictionary_mut(p) { for k in [&b"Thumb"[..], b"PieceInfo", b"Metadata", b"StructParents"] { x.remove(k); } } }
    d.prune_objects();
}
