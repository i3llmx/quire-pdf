//! Per-document UI state.
use crate::edit::{Picture, Spec};
use crate::engine::*;
use crate::fonts::Style;
use crate::geom::{P, R};
use crate::textedit::{Item, Items};
use eframe::egui::{Pos2, Rect, TextureHandle, Vec2, pos2, vec2};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Fit { Width, Page, Free }
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Flow { Scroll, Single, Two }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode { Read, Comment, Edit, Pages, Forms, Sign, Protect, Tools }
#[derive(Clone, PartialEq, Debug)]
pub enum Tool { Select, Hand, Highlight, Underline, Strike, Squiggly, Note, Pen, Eraser, Rect, Oval, Line, Arrow, TextBox, Stamp(String), Sign(usize), Object, AddText, AddImage, Link, Crop, Redact, Field(u8) }
impl Tool {
    pub fn marks_text(&self) -> Option<AK> { Some(match self { Tool::Highlight => AK::Highlight, Tool::Underline => AK::Underline, Tool::Strike => AK::Strike, Tool::Squiggly => AK::Squiggly, _ => return None }) }
}
pub struct Tex { pub want: Want, pub tex: Option<TextureHandle> }
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sel { pub a: (usize, usize), pub b: (usize, usize) }
impl Sel { pub fn ordered(&self) -> ((usize, usize), (usize, usize)) { if self.a <= self.b { (self.a, self.b) } else { (self.b, self.a) } } }

pub enum EditKind { NewText, NewBox, Block { idx: usize, old: String }, BoxText(Box<Annot>), Note(Option<usize>), Field(Box<Widget>) }
pub struct Editing { pub page: usize, pub kind: EditKind, pub text: String, pub style: Style, pub orig: Style, /** page space */ pub r: R, pub focus: bool }

pub enum Drag {
    None, Text, Pan, Shape(usize, P, P), Ink(usize, Vec<P>), Erase(usize),
    /// Moving or resizing the current selection; handle 0 moves, 1–8 resize.
    Move { page: usize, handle: u8, from: R, start: P, now: R },
}
#[derive(Clone)]
pub enum Picked { Annot(usize, Box<Annot>), Item(usize, Item) }
impl Picked {
    pub fn page(&self) -> usize { match self { Picked::Annot(p, _) | Picked::Item(p, _) => *p } }
    pub fn rect(&self) -> R { match self { Picked::Annot(_, a) => a.r, Picked::Item(_, i) => i.r } }
}
#[derive(Default)]
pub struct Find { pub q: String, pub case: bool, pub word: bool, pub id: u64, pub hits: BTreeMap<usize, Vec<Hit>>, pub done: bool, pub cur: Option<(usize, usize)>, pub scanned: usize, pub ran: String }

pub struct Tab {
    pub id: u64, pub path: Option<PathBuf>, pub name: String, pub info: Info,
    pub revs: Vec<u64>, pub data: HashMap<usize, (u64, Arc<PageData>)>, pub items: HashMap<usize, (u64, Arc<Items>)>, pub asked: HashSet<(usize, u64, bool)>,
    pub tex: HashMap<usize, Tex>, pub thumbs: HashMap<usize, Tex>,
    pub mode: Mode, pub tool: Tool, pub scroll: Vec2, pub zoom: f32, pub fit: Fit, pub flow: Flow, pub turn: i32, pub page: usize, pub jump: Option<(usize, Option<P>)>,
    pub sel: Option<Sel>, pub picked: Option<Picked>, pub drag: Drag, pub editing: Option<Editing>,
    pub marks: Vec<(usize, R)>, pub pages: BTreeSet<usize>, pub anchor: usize, pub find: Find,
    pub notes: Option<(u64, Vec<(usize, Annot)>)>, pub notes_busy: bool, pub gen_: u64, pub picture: Option<Picture>, pub busy: Option<String>, pub backed_up: u64, pub view: Rect,
    pub back: Vec<(usize, Vec2)>, pub repick: Option<(usize, R)>, /** the change `repick` waits for has landed */ pub armed: bool,
}
impl Tab {
    pub fn new(id: u64, path: Option<PathBuf>, name: String, info: Info, flow: Flow) -> Tab {
        let n = info.sizes.len();
        Tab { id, path, name, info, revs: vec![1; n], data: HashMap::new(), items: HashMap::new(), asked: HashSet::new(), tex: HashMap::new(), thumbs: HashMap::new(),
            mode: Mode::Read, tool: Tool::Select, scroll: Vec2::ZERO, zoom: 1., fit: Fit::Width, flow, turn: 0, page: 0, jump: None, sel: None, picked: None, drag: Drag::None, editing: None,
            marks: vec![], pages: BTreeSet::new(), anchor: 0, find: Find::default(), notes: None, notes_busy: false, gen_: 1, picture: None, busy: None, backed_up: 0, view: Rect::ZERO, back: vec![], repick: None, armed: false }
    }
    pub fn n(&self) -> usize { self.info.sizes.len() }
    pub fn title(&self) -> String { format!("{}{}", if self.info.modified { "• " } else { "" }, self.name) }
    pub fn size(&self, i: usize) -> Vec2 { let s = self.info.sizes[i]; if self.turn % 2 == 0 { vec2(s.0, s.1) } else { vec2(s.1, s.0) } }
    /// A page (or with `None` every page) changed: forget what was derived from it.
    pub fn bump(&mut self, page: Option<usize>, info: Info) {
        self.info = info;
        self.gen_ += 1;
        let n = self.n();
        self.revs.resize(n, 1);
        match page { Some(p) => self.revs[p] += 1, None => { let m = self.revs.iter().max().copied().unwrap_or(1) + 1; self.revs.fill(m); self.sel = None; } }
        if page.is_none() { self.pages.retain(|p| *p < n); self.marks.retain(|m| m.0 < n); self.tex.retain(|p, _| *p < n); self.thumbs.retain(|p, _| *p < n); self.data.clear(); self.items.clear(); }
        self.page = self.page.min(n - 1);
        self.asked.clear();
        self.picked = None;
        self.armed = self.repick.is_some();
        self.find.hits.clear();
        self.find.ran.clear();
        self.find.cur = None;
    }
    /// Page rectangles in content coordinates at the current zoom, plus the content size.
    pub fn layout(&self, avail: Vec2) -> (Vec<Rect>, Vec2) {
        const GAP: f32 = 14.;
        let k = self.scale();
        let mut v = Vec::with_capacity(self.n());
        let mut y = GAP;
        let mut w: f32 = 0.;
        match self.flow {
            Flow::Scroll => for i in 0..self.n() { let s = self.size(i) * k; v.push(Rect::from_min_size(pos2(-s.x / 2., y), s)); y += s.y + GAP; w = w.max(s.x); },
            Flow::Single => {
                for i in 0..self.n() { let s = self.size(i) * k; v.push(if i == self.page { Rect::from_min_size(pos2(-s.x / 2., GAP.max((avail.y - s.y) / 2.)), s) } else { Rect::NOTHING }); }
                let s = self.size(self.page) * k;
                (y, w) = (s.y + 2. * GAP, s.x);
            }
            Flow::Two => for i in (0..self.n()).step_by(2) {
                let a = self.size(i) * k;
                v.push(Rect::from_min_size(pos2(-a.x - GAP / 4., y), a));
                let mut h = a.y; let mut half = a.x;
                if i + 1 < self.n() { let b = self.size(i + 1) * k; v.push(Rect::from_min_size(pos2(GAP / 4., y), b)); h = h.max(b.y); half = half.max(b.x); }
                y += h + GAP; w = w.max(2. * half + GAP);
            },
        }
        let w = (w + 2. * GAP).max(avail.x);
        for r in &mut v { *r = r.translate(vec2(w / 2., 0.)); }
        (v, vec2(w, y.max(avail.y)))
    }
    /// Screen points per PDF point.
    pub fn scale(&self) -> f32 { self.zoom * 96. / 72. }
    pub fn refit(&mut self, avail: Vec2) {
        let s = self.size(self.page.min(self.n() - 1));
        let cols = if self.flow == Flow::Two { 2. } else { 1. };
        let fw = (avail.x - 34.) / (s.x * cols) * 0.75;
        match self.fit { Fit::Width => self.zoom = fw, Fit::Page => self.zoom = fw.min((avail.y - 28.) / s.y * 0.75), Fit::Free => {} }
        self.zoom = self.zoom.clamp(0.08, 64.);
    }
    pub fn go(&mut self, page: usize, at: Option<P>) { self.back.push((self.page, self.scroll)); if self.back.len() > 100 { self.back.remove(0); } self.jump = Some((page.min(self.n() - 1), at)); }
    pub fn page_data(&self, p: usize) -> Option<Arc<PageData>> { self.data.get(&p).map(|d| d.1.clone()) }
    pub fn selected_text(&self) -> String {
        let Some(s) = self.sel else { return String::new() };
        let (a, b) = s.ordered();
        let mut out = String::new();
        for p in a.0..=b.0 {
            let Some(d) = self.data.get(&p) else { continue };
            let n = d.1.chars.len();
            let (i, j) = (if p == a.0 { a.1 } else { 0 }, if p == b.0 { b.1 } else { n });
            out.extend(d.1.chars[i.min(n)..j.min(n)].iter().map(|c| c.c));
            if p < b.0 { out.push('\n'); }
        }
        out.replace("\r\n", "\n")
    }
    /// Selected text as one rectangle per line, in page space.
    pub fn sel_rects(&self, p: usize) -> Vec<R> {
        let (Some(s), Some(d)) = (self.sel, self.data.get(&p)) else { return vec![] };
        let (a, b) = s.ordered();
        if p < a.0 || p > b.0 { return vec![]; }
        let n = d.1.chars.len();
        line_rects(&d.1, if p == a.0 { a.1 } else { 0 }, if p == b.0 { b.1 } else { n })
    }
}
/// Merge a run of characters into per-line rectangles.
pub fn line_rects(d: &PageData, i: usize, j: usize) -> Vec<R> {
    let n = d.chars.len();
    let upright = d.geom.rot % 2 == 0;
    let mut v: Vec<R> = vec![];
    for c in &d.chars[i.min(n)..j.min(n).max(i.min(n))] {
        if c.gen_ || matches!(c.c, '\r' | '\n') || (c.r.w() <= 0. && c.r.h() <= 0.) { continue; }
        if let Some(l) = v.last_mut() {
            let (o, h, gap) = if upright { (l.t.min(c.r.t) - l.b.max(c.r.b), l.h().min(c.r.h()), (c.r.l - l.r).max(l.l - c.r.r)) } else { (l.r.min(c.r.r) - l.l.max(c.r.l), l.w().min(c.r.w()), (c.r.b - l.t).max(l.b - c.r.t)) };
            if o > h * 0.5 && gap < 3. * h { *l = l.union(&c.r); continue; }
        }
        v.push(c.r);
    }
    v
}
/// Caret position nearest to a display-space point.
pub fn caret(d: &PageData, at: P) -> Option<usize> {
    let mut best = (f32::MAX, 0);
    for (i, c) in d.chars.iter().enumerate() {
        if c.gen_ || (c.r.w() <= 0. && c.r.h() <= 0.) { continue; }
        let (a, b) = (d.geom.to_display((c.r.l, c.r.b)), d.geom.to_display((c.r.r, c.r.t)));
        let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
        let (dx, dy) = ((x0 - at.0).max(at.0 - x1).max(0.), (y0 - at.1).max(at.1 - y1).max(0.));
        let k = dx + dy * 4.;
        if k < best.0 { best = (k, i + (at.0 > (x0 + x1) / 2.) as usize); }
    }
    (best.0 < f32::MAX).then_some(best.1)
}
pub fn spec_from(kind: AK, r: R, color: [u8; 4], width: f32, author: &str) -> Spec { let mut s = Spec::new(kind, r); s.color = color; s.width = width; s.author = author.into(); s }
pub fn p2(p: Pos2) -> P { (p.x, p.y) }
