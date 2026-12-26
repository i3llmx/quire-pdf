//! Editing text that is already on the page: find paragraphs, then rewrite only the lines that change.
use crate::engine::{Doc, Res};
use crate::ffi::*;
use crate::fonts::{self, Style};
use crate::geom::{P, R};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub enum Kind { Text(usize), Image, Path, Group }
#[derive(Clone, Debug)]
pub struct Item { pub kind: Kind, pub objs: Vec<usize>, pub r: R }
#[derive(Clone, Debug)]
pub struct Block { pub text: String, pub style: Style, pub r: R, pub angle: f32, pub leading: f32 }
#[derive(Clone, Debug, Default)]
pub struct Items { pub items: Vec<Item>, pub blocks: Vec<Block> }

#[derive(Clone)]
struct Word { s: String, x0: f32, x1: f32, v: f32, obj: usize, size: f32, ang: f32, glued: bool, r: R }
#[derive(Clone, Default)]
struct Line { words: Vec<Word>, hard: bool }
impl Line {
    fn x0(&self) -> f32 { self.words[0].x0 }
    fn x1(&self) -> f32 { self.words.last().unwrap().x1 }
    fn v(&self) -> f32 { self.words[0].v }
    fn size(&self) -> f32 { self.words.iter().map(|w| w.size).fold(0., f32::max) }
    fn text(&self) -> String { let mut s = String::new(); for (i, w) in self.words.iter().enumerate() { if i > 0 && !w.glued { s.push(' '); } s += &w.s; } s }
}
struct Para { lines: Vec<Line>, lead: f32, center: bool }
impl Para {
    fn text(&self) -> String {
        let mut s = String::new();
        for (i, l) in self.lines.iter().enumerate() { s += &l.text(); if i + 1 < self.lines.len() { s.push(if l.hard { '\n' } else { ' ' }); } }
        s
    }
    fn left(&self) -> f32 { self.lines.iter().map(|l| l.x0()).fold(f32::MAX, f32::min) }
    fn right(&self) -> f32 { self.lines.iter().map(|l| l.x1()).fold(f32::MIN, f32::max) }
}
struct Src { h: H, font: H, fsize: f32, m: Matrix, color: [u8; 4], mode: i32 }
struct Layout { paras: Vec<Para>, src: HashMap<usize, Src>, adv: HashMap<(usize, char), f32>, used: HashSet<usize> }

fn uv(a: f32, (x, y): P) -> P { let (s, c) = a.sin_cos(); (x * c + y * s, -x * s + y * c) }
fn xy(a: f32, (u, v): P) -> P { let (s, c) = a.sin_cos(); (u * c - v * s, u * s + v * c) }

fn analyse(d: &mut Doc, page: usize) -> Res<Layout> {
    let p = d.page(page)?;
    let mut src = HashMap::new();
    let mut by_handle = HashMap::new();
    unsafe {
        for i in 0..FPDFPage_CountObjects(p) {
            let h = FPDFPage_GetObject(p, i);
            if FPDFPageObj_GetType(h) != 1 { continue; }
            let (mut m, mut fsize, mut c) = (Matrix::default(), 0., [0u32, 0, 0, 255]);
            FPDFPageObj_GetMatrix(h, &mut m);
            FPDFTextObj_GetFontSize(h, &mut fsize);
            let [r, g, b, a] = &mut c;
            FPDFPageObj_GetFillColor(h, r, g, b, a);
            by_handle.insert(h as usize, i as usize);
            src.insert(i as usize, Src { h, font: FPDFTextObj_GetFont(h), fsize, m, color: c.map(|v| v as u8), mode: FPDFTextObj_GetTextRenderMode(h) });
        }
        let mut adv = HashMap::new();
        let mut words: Vec<Word> = vec![];
        let t = d.text_page(page)?;
        if t.is_null() { return Ok(Layout { paras: vec![], src, adv, used: HashSet::new() }); }
        let mut brk = true;
        for k in 0..FPDFText_CountChars(t).max(0) {
            let c = char::from_u32(FPDFText_GetUnicode(t, k)).unwrap_or('\u{fffd}');
            let obj = by_handle.get(&(FPDFText_GetTextObject(t, k) as usize)).copied();
            let (Some(obj), false) = (obj, FPDFText_IsGenerated(t, k) == 1) else { brk |= !matches!(c, '\r' | '\n'); continue }; // positions decide where lines end
            let s = &src[&obj];
            if s.mode == 3 || s.mode == 7 { continue; } // invisible OCR layer
            let mut ang = -FPDFText_GetCharAngle(t, k); // PDFium measures clockwise
            if ang < -std::f32::consts::PI + 0.01 { ang += std::f32::consts::TAU; }
            let (mut ox, mut oy, mut b) = (0f64, 0f64, RectF::default());
            FPDFText_GetCharOrigin(t, k, &mut ox, &mut oy);
            FPDFText_GetLooseCharBox(t, k, &mut b);
            let r = R::new((b.left, b.bottom), (b.right, b.top));
            let (u, v) = uv(ang, (ox as f32, oy as f32));
            let size = (s.fsize * (s.m.c * s.m.c + s.m.d * s.m.d).sqrt()).abs().max(0.5);
            let q = (ang / std::f32::consts::FRAC_PI_2).round();
            let w = if (ang - q * std::f32::consts::FRAC_PI_2).abs() < 0.02 { if q as i32 % 2 == 0 { r.w() } else { r.h() } } else { size * 0.5 };
            // Characters spelled out of one ligature glyph share it, so their widths say nothing about the single letters.
            let twin = |j: i32| { let (mut x, mut y) = (0f64, 0f64); j >= 0 && FPDFText_IsGenerated(t, j) != 1 && FPDFText_GetCharOrigin(t, j, &mut x, &mut y) != 0 && (x - ox).abs() + (y - oy).abs() < 0.01 };
            if !twin(k - 1) && !twin(k + 1) && w > 0. { adv.entry((s.font as usize, c)).or_insert(w / size); }
            if c.is_whitespace() { brk = true; continue; }
            if let Some(l) = words.last_mut() {
                let near = (l.v - v).abs() < 0.2 * size && (l.ang - ang).abs() < 0.02 && u >= l.x0 - 0.01 && u - l.x1 < 0.25 * size;
                if !brk && near && l.obj == obj { l.s.push(c); l.x1 = l.x1.max(u + w); l.r = l.r.union(&r); continue; }
                let glued = !brk && near;
                words.push(Word { s: c.into(), x0: u, x1: u + w, v, obj, size, ang, glued, r });
            } else { words.push(Word { s: c.into(), x0: u, x1: u + w, v, obj, size, ang, glued: false, r }); }
            brk = false;
        }
        FPDFText_ClosePage(t);

        let mut lines: Vec<Line> = vec![];
        for mut w in words {
            if let Some(l) = lines.last_mut() {
                let p = l.words.last().unwrap();
                let s = p.size.max(w.size);
                if (p.ang - w.ang).abs() < 0.02 && (p.v - w.v).abs() < 0.35 * s && w.x0 >= p.x0 - 0.01 && w.x0 - p.x1 < 1.3 * s { l.words.push(w); continue; }
                // Text running against the page comes back last word first.
                let f = &l.words[0];
                if w.ang.abs() > 0.02 && (f.ang - w.ang).abs() < 0.02 && (f.v - w.v).abs() < 0.35 * s && w.x0 < f.x0 && f.x0 - w.x1 < 1.3 * s { l.words.insert(0, w); continue; }
            }
            w.glued = false;
            lines.push(Line { words: vec![w], hard: false });
        }
        let mut paras: Vec<Para> = vec![];
        for l in lines {
            // Usually the previous paragraph, but columns and tables can interleave, so look a little further back.
            let fits = |p: &Para| -> bool {
                let q = p.lines.last().unwrap();
                let (s, gap) = (q.size(), q.v() - l.v());
                let same = (l.size() / s - 1.).abs() < 0.12 && (q.words[0].ang - l.words[0].ang).abs() < 0.02;
                let lead_ok = gap > 0.8 * s && if p.lines.len() > 1 { (gap / p.lead - 1.).abs() < 0.12 } else { gap < 1.75 * s };
                let left = (l.x0() - p.left()).abs() < 0.15 * s || (p.lines.len() == 1 && l.x0() < q.x0() && q.x0() - l.x0() < 4. * s);
                let mid = ((l.x0() + l.x1()) - (q.x0() + q.x1())).abs() < 0.5 * s && (p.center || p.lines.len() == 1);
                same && lead_ok && (left || mid)
            };
            let from = paras.len().saturating_sub(8);
            if let Some(p) = paras[from..].iter_mut().rev().find(|p| fits(p)) {
                let q = p.lines.last().unwrap();
                if p.lines.len() == 1 { p.lead = q.v() - l.v(); p.center = (l.x0() - q.x0()).abs() >= 0.15 * q.size() && ((l.x0() + l.x1()) - (q.x0() + q.x1())).abs() < 0.5 * q.size(); }
                p.lines.push(l);
                continue;
            }
            let lead = l.size() * 1.2;
            paras.push(Para { lines: vec![l], lead, center: false });
        }
        for p in &mut paras {
            let right = p.right();
            for i in 1..p.lines.len() {
                let next = p.lines[i].words[0].clone();
                let need = next.x1 - next.x0 + 0.3 * next.size;
                let l = &mut p.lines[i - 1];
                l.hard = !p.center && l.x1() + need < right - 0.2 * next.size;
            }
        }
        let used = paras.iter().flat_map(|p| &p.lines).flat_map(|l| &l.words).map(|w| w.obj).collect();
        Ok(Layout { paras, src, adv, used })
    }
}
fn font_style(s: &Src, size: f32) -> Style {
    let mut b = [0u8; 256];
    let (n, mut it) = (unsafe { FPDFFont_GetBaseFontName(s.font, b.as_mut_ptr(), 256) }, 0);
    let name = String::from_utf8_lossy(&b[..n.clamp(1, 256) - 1]).into_owned();
    unsafe { FPDFFont_GetItalicAngle(s.font, &mut it) };
    let (family, bold, italic) = fonts::match_pdf(&name, unsafe { FPDFFont_GetWeight(s.font) }, unsafe { FPDFFont_GetFlags(s.font) }, it != 0);
    Style { family, bold, italic, size, color: s.color }
}
pub fn bounds(o: H) -> R {
    let (mut l, mut b, mut r, mut t) = (0., 0., 0., 0.);
    unsafe { FPDFPageObj_GetBounds(o, &mut l, &mut b, &mut r, &mut t) };
    R::new((l, b), (r, t))
}

impl Doc {
    /// Everything on a page that can be selected in Edit mode.
    pub fn items(&mut self, page: usize) -> Res<Items> {
        let l = analyse(self, page)?;
        let pg = self.geom(page)?.bx;
        let p = self.page(page)?;
        let mut out = Items::default();
        for para in &l.paras {
            let words = para.lines.iter().flat_map(|l| &l.words);
            let r = words.clone().map(|w| w.r).reduce(|a, b| a.union(&b)).unwrap();
            let mut objs: Vec<usize> = words.map(|w| w.obj).collect();
            objs.sort(); objs.dedup();
            let w = &para.lines[0].words[0];
            out.items.push(Item { kind: Kind::Text(out.blocks.len()), objs, r });
            out.blocks.push(Block { text: para.text(), style: font_style(&l.src[&w.obj], w.size), r, angle: w.ang, leading: para.lead });
        }
        for i in 0..unsafe { FPDFPage_CountObjects(p) } as usize {
            if l.used.contains(&i) || out.items.len() > 6000 { continue; }
            let o = unsafe { FPDFPage_GetObject(p, i as i32) };
            let kind = match unsafe { FPDFPageObj_GetType(o) } { 2 | 4 => Kind::Path, 3 => Kind::Image, 5 => Kind::Group, _ => continue };
            let r = bounds(o);
            if !r.hits(&pg.grow(1.)) || (kind == Kind::Path && r.w() * r.h() > 0.9 * pg.w() * pg.h()) { continue; }
            out.items.push(Item { kind, objs: vec![i], r });
        }
        Ok(out)
    }
    fn objs(&mut self, page: usize, idx: &[usize]) -> Res<(H, Vec<H>)> {
        let p = self.page(page)?;
        let n = unsafe { FPDFPage_CountObjects(p) } as usize;
        if idx.iter().any(|i| *i >= n) { return Err("The page changed; select the item again.".into()); }
        Ok((p, idx.iter().map(|i| unsafe { FPDFPage_GetObject(p, *i as i32) }).collect()))
    }
    pub fn commit_page(&mut self, page: usize) -> Res<()> {
        let p = self.page(page)?;
        if unsafe { FPDFPage_GenerateContent(p) } == 0 { return Err("The page couldn't be rewritten.".into()); }
        Ok(())
    }
    /// Scale and move items so their bounds go from `from` to `to`.
    pub fn move_items(&mut self, page: usize, idx: &[usize], from: R, to: R) -> Res<()> {
        let (_, objs) = self.objs(page, idx)?;
        let (sx, sy) = (if from.w() > 0.01 { to.w() / from.w() } else { 1. }, if from.h() > 0.01 { to.h() / from.h() } else { 1. });
        for o in objs { unsafe { FPDFPageObj_Transform(o, sx as f64, 0., 0., sy as f64, (to.l - from.l * sx) as f64, (to.b - from.b * sy) as f64) } }
        self.commit_page(page)
    }
    pub fn delete_items(&mut self, page: usize, idx: &[usize]) -> Res<()> {
        let (p, objs) = self.objs(page, idx)?;
        for o in objs { unsafe { FPDFPage_RemoveObject(p, o); FPDFPageObj_Destroy(o) } }
        self.commit_page(page)
    }

    /// Replace a paragraph's text. Unchanged lines are left alone; changed ones are reflowed in the
    /// original font when it has the letters, otherwise in the closest installed font.
    pub fn set_block(&mut self, page: usize, index: usize, old: &str, new: &str, restyle: Option<Style>) -> Res<()> {
        let l = analyse(self, page)?;
        let g = self.geom(page)?;
        let para = l.paras.get(index).filter(|p| p.text() == old).ok_or("The page changed; select the text again.")?;
        let new = new.replace('\r', "");
        #[derive(Clone)]
        struct Tok { s: String, src: usize, line: usize, glued: bool }
        let mut olds: Vec<Tok> = vec![];
        for (i, ln) in para.lines.iter().enumerate() {
            for w in &ln.words { olds.push(Tok { s: w.s.clone(), src: w.obj, line: i, glued: w.glued }); }
            if ln.hard { olds.push(Tok { s: "\n".into(), src: 0, line: i, glued: false }); }
        }
        // Tokenise the new text, walking the old tokens alongside so glued fragments keep their own style.
        let split = |t: &str| -> Vec<String> {
            let mut v = vec![];
            for (i, para) in t.split('\n').enumerate() { if i > 0 { v.push("\n".to_string()); } v.extend(para.split_whitespace().map(String::from)); }
            v
        };
        let whole = |toks: &[Tok]| -> Vec<(String, usize, usize)> { // joined words: text, first token, one past last
            let mut v: Vec<(String, usize, usize)> = vec![];
            for (i, t) in toks.iter().enumerate() { if t.glued && i > 0 { let l = v.last_mut().unwrap(); l.0 += &t.s; l.2 = i + 1; } else { v.push((t.s.clone(), i, i + 1)); } }
            v
        };
        let (ow, nw) = (whole(&olds), split(&new));
        let pre = ow.iter().zip(&nw).take_while(|(a, b)| a.0 == **b).count();
        let suf = ow[pre..].iter().rev().zip(nw[pre..].iter().rev()).take_while(|(a, b)| a.0 == **b).count();
        if pre == ow.len() && pre == nw.len() && restyle.is_none() { return Ok(()); }
        let mut toks: Vec<Tok> = vec![];
        let mut from_old: Vec<Option<usize>> = vec![]; // token -> old token it came from
        let push_old = |w: &(String, usize, usize), toks: &mut Vec<Tok>, fo: &mut Vec<Option<usize>>| for i in w.1..w.2 { toks.push(olds[i].clone()); fo.push(Some(i)); };
        for w in &ow[..pre] { push_old(w, &mut toks, &mut from_old); }
        for (k, s) in nw[pre..nw.len() - suf].iter().enumerate() {
            let near = ow.get(pre + k).filter(|_| pre + k < ow.len() - suf).or(ow.get(pre.wrapping_sub(1))).or(ow.first()).map(|w| &olds[w.1]);
            let src = near.filter(|t| t.s != "\n").map(|t| t.src).unwrap_or(para.lines[0].words[0].obj);
            toks.push(Tok { s: s.clone(), src, line: 0, glued: false });
            from_old.push(None);
        }
        for w in &ow[ow.len() - suf..] { push_old(w, &mut toks, &mut from_old); }

        let start_line = if restyle.is_some() { 0 } else { ow.get(pre).or(ow.last()).map_or(0, |w| olds[w.1].line) };
        let start_tok = olds.iter().position(|t| t.line == start_line).unwrap_or(0);
        let ang = para.lines[0].words[0].ang;
        let scale = restyle.as_ref().map_or(1., |s| s.size / para.lines[0].words[0].size);
        let lead = para.lead * scale;
        let limit = if para.lines.len() > 1 { para.right() + 0.02 * para.lines[0].size() } else {
            let edge = [(g.bx.l, g.bx.b), (g.bx.r, g.bx.b), (g.bx.l, g.bx.t), (g.bx.r, g.bx.t)].map(|c| uv(ang, c).0).into_iter().fold(f32::MIN, f32::max);
            (edge - 18.).max(para.right())
        };
        let charset = |font: usize, s: &str| s.chars().all(|c| l.adv.contains_key(&(font, c)));
        struct Run { s: String, src: usize, x: f32, w: f32, sys: Option<Style> }
        let make = |s: &str, src: usize, x: f32| -> Run {
            let o = &l.src[&src];
            let size = (o.fsize * (o.m.c * o.m.c + o.m.d * o.m.d).sqrt()).abs();
            if let Some(r) = &restyle { return Run { s: s.into(), src, x, w: fonts::width(s, r), sys: Some(r.clone()) }; }
            if charset(o.font as usize, s) {
                Run { s: s.into(), src, x, w: s.chars().map(|c| l.adv[&(o.font as usize, c)]).sum::<f32>() * size, sys: None }
            } else { let st = font_style(o, size); Run { s: s.into(), src, x, w: fonts::width(s, &st), sys: Some(st) } }
        };
        let space = |t: &Tok| -> f32 {
            if let Some(r) = &restyle { return fonts::width(" ", r); }
            let o = &l.src[&t.src];
            l.adv.get(&(o.font as usize, ' ')).copied().filter(|a| *a > 0.1).unwrap_or(0.26) * (o.fsize * (o.m.c * o.m.c + o.m.d * o.m.d).sqrt()).abs()
        };
        let mut lines_out: Vec<(usize, Vec<Run>, f32)> = vec![]; // line index, runs, width
        let (mut li, mut i, mut resync) = (start_line, start_tok, None);
        while i < toks.len() {
            let left = if restyle.is_none() && !para.center && li < para.lines.len() && (li > 0 || para.lines.len() == 1 || start_line == 0) { para.lines[li].x0() } else { para.left() };
            let (mut x, mut runs) = (0., Vec::<Run>::new());
            let mut n = 0;
            while i < toks.len() && toks[i].s != "\n" {
                let t = &toks[i];
                let sp = if n == 0 || t.glued { 0. } else { space(t) };
                let r = make(&t.s, t.src, x + sp);
                let rest: f32 = toks[i + 1..].iter().take_while(|t| t.glued).map(|t| make(&t.s, t.src, 0.).w).sum(); // the rest of this word
                if n > 0 && !t.glued && left + x + sp + r.w + rest > limit { break; }
                x += sp + r.w;
                runs.push(r);
                n += 1; i += 1;
            }
            if i < toks.len() && toks[i].s == "\n" { i += 1; }
            lines_out.push((li, runs, x));
            li += 1;
            // Back in step with the original line breaks: everything below can stay as it is.
            if restyle.is_none() && i < toks.len() && i >= from_old.len() - ow[ow.len() - suf..].iter().map(|w| w.2 - w.1).sum::<usize>() {
                if let Some(k) = from_old[i] { if olds[k].line == li && (k == 0 || olds[k - 1].line == li - 1) { resync = Some(li); break; } }
            }
        }
        let end_line = resync.unwrap_or(para.lines.len());
        let gone: HashSet<usize> = para.lines[start_line.min(end_line)..end_line].iter().flat_map(|l| &l.words).map(|w| w.obj).collect();
        // Objects can also carry words outside the lines being replaced; those get re-emitted in place.
        let mut keep: Vec<&Word> = vec![];
        for (pi, p2) in l.paras.iter().enumerate() { for (k, ln) in p2.lines.iter().enumerate() {
            if pi == index && k >= start_line && k < end_line { continue; }
            keep.extend(ln.words.iter().filter(|w| gone.contains(&w.obj)));
        } }
        let p = self.page(page)?;
        let at = gone.iter().min().copied().unwrap_or(unsafe { FPDFPage_CountObjects(p) } as usize);
        let mut fresh: Vec<(H, String, usize, P, Style)> = vec![]; // original-font objects to verify
        let mut objs: Vec<H> = vec![];
        let orig = |this: &Doc, s: &str, src: usize, pos: P| -> Option<H> { unsafe {
            let o = &l.src[&src];
            let h = FPDFPageObj_CreateTextObj(this.h, o.font, o.fsize);
            if h.is_null() { return None; }
            if FPDFText_SetText(h, wide(s).as_ptr()) == 0 { FPDFPageObj_Destroy(h); return None; }
            FPDFPageObj_SetMatrix(h, &Matrix { e: pos.0, f: pos.1, ..o.m });
            let c = o.color.map(|v| v as u32);
            FPDFPageObj_SetFillColor(h, c[0], c[1], c[2], c[3]);
            Some(h)
        } };
        let (sn, cs) = ang.sin_cos();
        for w in keep {
            let pos = xy(ang, (w.x0, w.v));
            let h = orig(self, &w.s, w.obj, pos).ok_or("This text can't be edited safely.")?;
            objs.push(h);
        }
        for (k, runs, w) in lines_out {
            let v = if restyle.is_some() { para.lines[0].v() - lead * k as f32 } else if k < para.lines.len() { para.lines[k].v() } else { para.lines.last().unwrap().v() - lead * (k + 1 - para.lines.len()) as f32 };
            let left = if para.center { (para.left() + para.right() - w) / 2. } else if k < para.lines.len() { para.lines[k].x0() } else { para.left() };
            // Join neighbouring runs that share a source so spaces stay real characters.
            let mut joined: Vec<Run> = vec![];
            for r in runs {
                if let Some(l0) = joined.last_mut() {
                    let gap = r.x - (l0.x + l0.w);
                    let sp = if gap > 0.01 { " " } else { "" };
                    let font = l.src[&r.src].font as usize;
                    if l0.src == r.src && l0.sys == r.sys && (r.sys.is_some() || sp.is_empty() || charset(font, " ")) { l0.s = format!("{}{}{}", l0.s, sp, r.s); l0.w = r.x + r.w - l0.x; continue; }
                }
                joined.push(r);
            }
            for r in joined {
                let pos = xy(ang, (left + r.x, v));
                match r.sys {
                    None => {
                        let o = &l.src[&r.src];
                        let st = font_style(o, (o.fsize * (o.m.c * o.m.c + o.m.d * o.m.d).sqrt()).abs());
                        match orig(self, &r.s, r.src, pos) {
                            Some(h) => { fresh.push((h, r.s, objs.len(), pos, st)); objs.push(h); }
                            None => objs.extend(self.text_objs(&r.s, &st, [cs, sn, -sn, cs, pos.0, pos.1])?),
                        }
                    }
                    Some(st) => objs.extend(self.text_objs(&r.s, &st, [cs, sn, -sn, cs, pos.0, pos.1])?),
                }
            }
        }
        unsafe {
            for g in &gone { FPDFPage_RemoveObject(p, l.src[g].h); }
            for (k, o) in objs.iter().enumerate() { if FPDFPage_InsertObjectAtIndex(p, *o, at + k) == 0 { FPDFPage_InsertObject(p, *o); } }
            for g in &gone { FPDFPageObj_Destroy(l.src[g].h); }
        }
        // Some subset fonts accept text they can't represent. Read it back; swap in a system font if it's wrong.
        let mut got: HashMap<usize, String> = HashMap::new();
        unsafe {
            let t = FPDFText_LoadPage(p);
            for k in 0..FPDFText_CountChars(t).max(0) {
                if FPDFText_IsGenerated(t, k) == 1 { continue; }
                if let Some(c) = char::from_u32(FPDFText_GetUnicode(t, k)).filter(|c| !c.is_whitespace()) { got.entry(FPDFText_GetTextObject(t, k) as usize).or_default().push(c); }
            }
            FPDFText_ClosePage(t);
        }
        for (h, s, _, pos, st) in fresh {
            let want: String = s.chars().filter(|c| !c.is_whitespace()).collect();
            if got.get(&(h as usize)).map_or(want.is_empty(), |g| *g == want) { continue; }
            for o in self.text_objs(&s, &st, [cs, sn, -sn, cs, pos.0, pos.1])? { unsafe { FPDFPage_InsertObject(p, o); } }
            unsafe { FPDFPage_RemoveObject(p, h); FPDFPageObj_Destroy(h); }
        }
        self.commit_page(page)
    }
}
