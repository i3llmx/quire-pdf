//! The engine for touch front ends. Every call takes and returns JSON; big binary data travels separately.
//!
//! All positions are display space: points from the top-left of the page as shown. PDFium must stay on
//! one thread, so the app makes every call from a single background thread, and documents live there.
use quire::edit::{Picture, Spec, parse_range};
use quire::engine::*;
use quire::fonts::{self, Style};
use quire::geom::{Geom, P, R};
use quire::select::{caret, line_rects, word_range};
use quire::structure::Squeeze;
use quire::textedit::Kind;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;

#[cfg(target_os = "android")]
mod android;

thread_local! { static DOCS: RefCell<(i64, HashMap<i64, Doc>)> = RefCell::new((0, HashMap::new())); }

pub fn start(dll: &std::path::Path) -> Res<()> { quire::ffi::load(dll) }
/// Ok(id), or Err("password") when one is needed or wrong.
pub fn open(data: Vec<u8>, pw: &str) -> Res<i64> {
    let d = Doc::open(data, pw).map_err(|e| match e { OpenErr::Password => "password".to_string(), OpenErr::Other(s) => s })?;
    Ok(keep(d))
}
fn keep(d: Doc) -> i64 { DOCS.with_borrow_mut(|s| { s.0 += 1; let id = s.0; s.1.insert(id, d); id }) }
pub fn close(id: i64) { DOCS.with_borrow_mut(|s| s.1.remove(&id)); }
fn with<T>(id: i64, f: impl FnOnce(&mut Doc) -> Res<T>) -> Res<T> { DOCS.with_borrow_mut(|s| f(s.1.get_mut(&id).ok_or("That document is closed.")?)) }

/// Fill `out` with RGBA pixels for part of a page. `full` is the whole page's size in pixels at this zoom.
pub fn render(id: i64, page: usize, full: [i32; 2], clip: [i32; 4], night: bool, out: &mut [u8]) -> Res<()> {
    with(id, |d| {
        let r = d.render(&Want { doc: 1, page, rev: 0, full, clip, turn: 0, night, thumb: false }, None)?.ok_or("cancelled")?;
        if out.len() < r.pixels.len() * 4 { return Err("buffer too small".into()); }
        for (o, c) in out.chunks_exact_mut(4).zip(&r.pixels) { o.copy_from_slice(&c.to_array()); }
        Ok(())
    })
}
/// The document (or a version of it) as a file.
pub fn export(id: i64, what: &str) -> Res<Vec<u8>> {
    with(id, |d| match what {
        "pdf" => Ok(d.bytes()?.to_vec()),
        "plain" => d.bytes_unprotected(),
        "docx" => d.docx(|_, _| {}),
        "txt" => { let mut s = String::new(); for i in 0..d.count() { s += &d.text(i)?; s += "\n\n"; } Ok(s.into_bytes()) }
        "small" => d.compress(Squeeze::Balanced),
        w => { let v = parse_range(w, d.count())?; Ok(d.extract(&v)?.bytes()?.to_vec()) }
    })
}

fn num(a: &Value, k: &str) -> f32 { a[k].as_f64().unwrap_or(0.) as f32 }
fn idx(a: &Value, k: &str) -> usize { a[k].as_u64().unwrap_or(0) as usize }
fn text<'a>(a: &'a Value, k: &str) -> &'a str { a[k].as_str().unwrap_or("") }
fn yes(a: &Value, k: &str) -> bool { a[k].as_bool().unwrap_or(false) }
/// "#rrggbb" or "#aarrggbb".
fn colour(a: &Value, k: &str, or: [u8; 4]) -> [u8; 4] {
    let s = text(a, k).trim_start_matches('#');
    let Ok(v) = u32::from_str_radix(s, 16) else { return or };
    let b = v.to_be_bytes();
    [b[1], b[2], b[3], if s.len() == 8 { b[0] } else { 255 }]
}
fn pages(a: &Value) -> Vec<usize> { a["pages"].as_array().map(|v| v.iter().filter_map(|x| x.as_u64().map(|x| x as usize)).collect()).unwrap_or_default() }
fn rect(g: &Geom, a: &Value) -> R { let (x, y) = (num(a, "x"), num(a, "y")); g.rect_to_page((x, y), (x + num(a, "w"), y + num(a, "h"))) }
fn shown(g: &Geom, r: &R) -> Value { let (a, b) = (g.to_display((r.l, r.b)), g.to_display((r.r, r.t))); json!([a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs()]) }
fn style(a: &Value) -> Style { Style { family: if text(a, "font").is_empty() { "Arial".into() } else { text(a, "font").into() }, bold: yes(a, "bold"), italic: yes(a, "italic"), size: if num(a, "size") > 0. { num(a, "size") } else { 14. }, color: colour(a, "color", [20, 20, 20, 255]) } }
fn marks(v: &[Mark], depth: usize, out: &mut Vec<Value>) { for m in v { if let Some(Target::Page(p, _)) = m.to { out.push(json!({"title": m.title, "page": p, "depth": depth})); } marks(&m.kids, depth + 1, out); } }
fn info(d: &mut Doc) -> Value {
    let i = d.info();
    let mut m = vec![];
    marks(&i.marks, 0, &mut m);
    json!({"sizes": i.sizes, "marks": m, "modified": i.modified, "undo": i.undo, "redo": i.redo, "locked": i.encrypted, "signed": i.signatures > 0, "title": d.meta("Title"),
        "canEdit": i.can(PERM_MODIFY), "canComment": i.can(PERM_ANNOT) || i.can(PERM_MODIFY), "canFill": i.can(PERM_FORM) || i.can(PERM_ANNOT) || i.can(PERM_MODIFY), "canCopy": i.can(PERM_COPY), "canPrint": i.can(PERM_PRINT)})
}
const KINDS: [(&str, AK); 4] = [("highlight", AK::Highlight), ("underline", AK::Underline), ("strike", AK::Strike), ("squiggly", AK::Squiggly)];

/// Read-only questions come first; everything after is an undoable change and returns fresh document info.
pub fn call(id: i64, op: &str, a: &Value, data: &[u8]) -> Res<Value> {
    let page = idx(a, "page");
    let at: P = (num(a, "x"), num(a, "y"));
    with(id, |d| {
        match op {
            "info" => return Ok(info(d)),
            "tap" => return tap(d, page, at),
            "select" => {
                let pd = d.page_data(page)?;
                let (Some(mut i), Some(mut j)) = (caret(&pd, at), caret(&pd, (num(a, "x2"), num(a, "y2")))) else { return Ok(json!({"text": "", "rects": []})) };
                if yes(a, "word") { match word_range(&pd, i) { Some(w) => (i, j) = w, None => return Ok(json!({"text": "", "rects": []})) } }
                if i > j { std::mem::swap(&mut i, &mut j); }
                let t: String = pd.chars[i..j].iter().map(|c| c.c).filter(|c| *c != '\r').collect();
                return Ok(json!({"from": i, "to": j, "text": t, "rects": line_rects(&pd, i, j).iter().map(|r| shown(&pd.geom, r)).collect::<Vec<_>>()}));
            }
            "search" => {
                let hits = d.find(page, text(a, "q"), false, false);
                if hits.is_empty() { return Ok(json!([])); }
                let pd = d.page_data(page)?;
                let cut = |i: usize, j: usize| pd.chars[i.min(pd.chars.len())..j.min(pd.chars.len())].iter().map(|c| c.c).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
                return Ok(hits.iter().map(|(i, n)| json!({"before": cut(i.saturating_sub(24), *i), "hit": cut(*i, i + n), "after": cut(i + n, i + n + 40), "rects": line_rects(&pd, *i, i + n).iter().map(|r| shown(&pd.geom, r)).collect::<Vec<_>>()})).collect());
            }
            "comments" => { let g = d.geom(page)?; return Ok(d.annots(page)?.iter().map(|x| json!({"idx": x.idx, "kind": format!("{:?}", x.kind), "text": x.text, "rect": shown(&g, &x.r)})).collect()); }
            "undo" | "redo" => { d.step(op == "undo")?; return Ok(info(d)); }
            "saved" => { d.mark_saved(); return Ok(info(d)); }
            _ => {}
        }
        let i = d.info();
        let may = match op { "field" => i.can(PERM_FORM) || i.can(PERM_ANNOT) || i.can(PERM_MODIFY), "mark" | "ink" | "note" | "box" | "sign" | "annot_move" | "annot_delete" | "annot_text" => i.can(PERM_ANNOT) || i.can(PERM_MODIFY), "rotate" | "delete" | "move" | "duplicate" | "blank" | "insert" => i.can(PERM_ASSEMBLE) || i.can(PERM_MODIFY), _ => i.can(PERM_MODIFY) };
        if !may { return Err("The author has restricted changes to this document.".into()); }
        let label = match op {
            "mark" => "highlight", "ink" => "drawing", "note" => "note", "box" => "text box", "sign" => "signature", "annot_move" => "move", "annot_delete" => "delete", "annot_text" => "edit note", "field" => "form entry", "text" => "text", "image" => "image", "block" => "text edit", "item_delete" => "delete",
            "rotate" => "rotation", "delete" => "delete pages", "move" => "page order", "duplicate" => "duplicate", "blank" | "insert" => "insert pages", "redact" => "redaction", "protect" => "password", "unprotect" => "remove password", "flatten" => "flatten", "watermark" => "watermark", "numbers" => "page numbers", "bookmark" => "bookmark", _ => return Err(format!("unknown action {op}")),
        };
        let mut flat = 0;
        d.edit(label, |d| change(d, op, a, data, page, at, &mut flat))?;
        let mut v = info(d);
        v["flattened"] = flat.into();
        Ok(v)
    })
}

fn spec(kind: AK, r: R, a: &Value) -> Spec { let mut s = Spec::new(kind, r); s.color = colour(a, "color", [214, 48, 49, 255]); s.width = if num(a, "width") > 0. { num(a, "width") } else { 2. }; s.author = text(a, "author").into(); s.text = text(a, "text").into(); s }
fn change(d: &mut Doc, op: &str, a: &Value, data: &[u8], page: usize, at: P, flat: &mut usize) -> Res<()> {
    let g = if page < d.count() { d.geom(page)? } else { Geom::default() };
    match op {
        "mark" => {
            let kind = KINDS.iter().find(|k| k.0 == text(a, "kind")).ok_or("unknown mark")?.1;
            let pd = d.page_data(page)?;
            let q = line_rects(&pd, idx(a, "from"), idx(a, "to"));
            let Some(f) = q.first().copied() else { return Err("There's no text there to mark.".into()) };
            let mut s = spec(kind, f, a);
            s.quads = q; s.width = 1.;
            d.add_annot(page, &s)
        }
        "ink" => {
            let mut s = spec(AK::Ink, R::default(), a);
            s.ink = a["strokes"].as_array().into_iter().flatten().map(|l| l.as_array().into_iter().flatten().map(|p| g.to_page((p[0].as_f64().unwrap_or(0.) as f32, p[1].as_f64().unwrap_or(0.) as f32))).collect::<Vec<P>>()).filter(|l| l.len() > 1).collect();
            if s.ink.is_empty() { return Err("Nothing was drawn.".into()); }
            d.add_annot(page, &s)
        }
        "note" => { let r = g.rect_to_page(at, (at.0 + 20., at.1 + 20.)); d.add_annot(page, &spec(AK::Note, r, a)) }
        "box" => { let mut s = spec(AK::Text, rect(&g, a), a); s.style = style(a); s.width = 0.; d.add_annot(page, &s) }
        "sign" => {
            // Strokes in 0..1 of the signature's own box, a picture, or a typed name.
            let mut s = spec(AK::Stamp, rect(&g, a), a);
            let (w, h) = (num(a, "w"), num(a, "h"));
            if !data.is_empty() { return d.add_annot_with(page, &s, Some(&Picture::read(data)?)); }
            if !s.text.is_empty() {
                s.kind = AK::Text; s.width = 0.;
                s.style = Style { family: "Segoe Script".into(), size: h * 0.55, color: s.color, ..Default::default() };
                let tw = fonts::width(&s.text, &s.style);
                if tw > w - 8. { s.style.size *= (w - 8.) / tw; }
            } else { s.ink = a["strokes"].as_array().into_iter().flatten().map(|l| l.as_array().into_iter().flatten().map(|p| g.to_page((at.0 + p[0].as_f64().unwrap_or(0.) as f32 * w, at.1 + p[1].as_f64().unwrap_or(0.) as f32 * h))).collect()).collect(); }
            d.add_annot(page, &s)
        }
        "annot_move" => { let x = d.annots(page)?.into_iter().find(|x| x.idx == idx(a, "idx")).ok_or("That comment no longer exists.")?; d.move_annot(page, &x, rect(&g, a)) }
        "annot_delete" => d.delete_annot(page, idx(a, "idx")),
        "annot_text" => {
            let x = d.annots(page)?.into_iter().find(|x| x.idx == idx(a, "idx")).ok_or("That comment no longer exists.")?;
            if x.kind == AK::Text { let mut s = Spec::of(&x); s.text = text(a, "text").into(); d.redo_annot(page, x.idx, &s) } else { d.set_note(page, x.idx, text(a, "text")) }
        }
        "field" => { let w = d.page_data(page)?.widgets.into_iter().find(|w| w.idx == idx(a, "idx")).ok_or("That field no longer exists.")?; d.set_field(page, &w, text(a, "value")) }
        "text" => d.add_text(page, at, if num(a, "w") > 0. { num(a, "w") } else { g.size().0 - at.0 - 12. }, text(a, "text"), &style(a)),
        "image" => { let p = Picture::read(data)?; d.add_image(page, rect(&g, a), &p) }
        "block" => d.set_block(page, idx(a, "idx"), text(a, "old"), text(a, "text"), None),
        "item_delete" => { let v: Vec<usize> = a["objs"].as_array().into_iter().flatten().filter_map(|x| x.as_u64().map(|x| x as usize)).collect(); d.delete_items(page, &v) }
        "rotate" => d.rotate_pages(&pages(a), a["turns"].as_i64().unwrap_or(1) as i32),
        "delete" => d.delete_pages(&pages(a)),
        "move" => d.move_pages(&pages(a), idx(a, "dest")),
        "duplicate" => d.duplicate(&pages(a)),
        "blank" => d.insert_blank(idx(a, "at"), g.size()),
        "insert" => {
            let src = if data.starts_with(b"%PDF") || data.windows(5).take(1024).any(|w| w == b"%PDF-") { let mut s = Doc::open(data.to_vec(), "").map_err(|e| match e { OpenErr::Password => "That file needs a password, so its pages can't be added.".to_string(), OpenErr::Other(e) => e })?; if s.encrypted() { s.unprotect()?; } s } else { Doc::from_images(&[Picture::read(data)?])? };
            let n = src.count();
            d.insert_from(idx(a, "at"), &src, &(0..n).collect::<Vec<_>>())
        }
        "redact" => {
            let mut by: std::collections::BTreeMap<usize, Vec<R>> = Default::default();
            for r in a["areas"].as_array().into_iter().flatten() { let p = idx(r, "page"); let g = d.geom(p)?; by.entry(p).or_default().push(rect(&g, r)); }
            if by.is_empty() { return Err("Nothing is marked.".into()); }
            for (p, r) in by { if d.redact(p, &r)? { *flat += 1; } }
            d.scrub_removed()
        }
        "protect" => { let p = text(a, "password"); if p.is_empty() { return Err("Enter a password.".into()); } d.protect(p, "", true, true, true) }
        "unprotect" => d.unprotect(),
        "flatten" => d.flatten(),
        "watermark" => { let n = d.count(); d.watermark(&(0..n).collect::<Vec<_>>(), text(a, "text"), &Style { bold: true, size: 64., color: [190, 30, 45, 64], ..Default::default() }, 45., false) }
        "numbers" => { let n = d.count(); d.header_footer(&(0..n).collect::<Vec<_>>(), &["", "", "", "", "{page} / {pages}", ""].map(String::from), &Style { size: 10., ..Default::default() }, 36., "", (1, 6)) }
        "bookmark" => d.add_mark(text(a, "title"), page, g.bx.t),
        _ => Err(format!("unknown action {op}")),
    }
}
/// What is under a finger? A form field, a comment, a link, then text or an object.
fn tap(d: &mut Doc, page: usize, at: P) -> Res<Value> {
    let pd = d.page_data(page)?;
    let g = pd.geom;
    let p = g.to_page(at);
    let near = |r: &R, k: f32| r.grow(k).has(p);
    if let Some(w) = pd.widgets.iter().rev().find(|w| near(&w.r, 4.) && w.kind != WK::Sign && w.kind != WK::Button) {
        return Ok(json!({"type": "field", "idx": w.idx, "kind": format!("{:?}", w.kind), "name": w.name, "value": w.value, "options": w.options, "on": w.on, "readonly": w.readonly, "multiline": w.multiline, "password": w.password, "rect": shown(&g, &w.r)}));
    }
    if let Some(x) = pd.annots.iter().rev().find(|x| if x.quads.is_empty() { near(&x.r, 6.) } else { x.quads.iter().any(|q| near(q, 3.)) }) {
        return Ok(json!({"type": "annot", "idx": x.idx, "kind": format!("{:?}", x.kind), "text": x.text, "author": x.author, "rect": shown(&g, &x.r)}));
    }
    if let Some(l) = pd.links.iter().find(|l| near(&l.r, 3.)) { return Ok(match &l.to { Target::Page(n, _) => json!({"type": "page", "page": n}), Target::Uri(u) => json!({"type": "link", "uri": u}) }); }
    let it = d.items(page)?;
    let hit = it.items.iter().filter(|i| near(&i.r, 3.)).min_by(|a, b| { let k = |i: &quire::textedit::Item| (!matches!(i.kind, Kind::Text(_)) as u8, i.r.w() * i.r.h()); k(a).partial_cmp(&k(b)).unwrap_or(std::cmp::Ordering::Equal) });
    Ok(match hit {
        Some(i) => { let mut v = json!({"type": "item", "kind": match i.kind { Kind::Text(_) => "text", Kind::Image => "image", _ => "shape" }, "objs": i.objs, "rect": shown(&g, &i.r)}); if let Kind::Text(n) = i.kind { v["idx"] = n.into(); v["text"] = it.blocks[n].text.clone().into(); } v }
        None => json!({"type": "none"}),
    })
}
