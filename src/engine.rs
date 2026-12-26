//! The engine thread: owns PDFium and every open document. The UI posts jobs and a list of
//! wanted renders; it never touches PDFium itself, so it never blocks on a slow page.
use crate::ffi::*;
use crate::geom::{Geom, P, R};
use crossbeam_channel::{Receiver, Sender, TryRecvError, unbounded};
use ecolor::Color32;
use std::collections::HashMap;
use std::ffi::{CString, c_int, c_void};
use std::sync::{Arc, Mutex};

pub type Res<T> = Result<T, String>;
pub type Job = Box<dyn FnOnce(&mut Engine) + Send>;

#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub doc: u64, pub page: usize, pub rev: u64,
    /// Full page size in pixels at this zoom, and the part of it to produce.
    pub full: [i32; 2], pub clip: [i32; 4],
    pub turn: i32, pub night: bool, pub thumb: bool,
}
pub struct Rendered { pub want: Want, pub size: [usize; 2], pub pixels: Vec<Color32> }

#[derive(Clone, Copy, Debug)]
pub struct Ch { pub c: char, pub r: R, pub gen_: bool }
#[derive(Clone, Debug)]
pub enum Target { Page(usize, Option<f32>), Uri(String) }
#[derive(Clone, Debug)]
pub struct Link { pub r: R, pub to: Target }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AK { Highlight, Underline, Strike, Squiggly, Note, Rect, Oval, Ink, Text, Stamp, Other }
#[derive(Clone, Debug)]
pub struct Annot {
    pub idx: usize, pub kind: AK, pub r: R, pub color: [u8; 4], pub fill: Option<[u8; 4]>, pub width: f32,
    pub text: String, pub author: String, pub tag: String, pub quads: Vec<R>, pub ink: Vec<Vec<P>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WK { Button, Check, Radio, Combo, List, Text, Sign }
#[derive(Clone, Debug)]
pub struct Widget { pub idx: usize, pub kind: WK, pub r: R, pub name: String, pub value: String, pub options: Vec<String>, pub on: bool, pub readonly: bool, pub multiline: bool, pub password: bool }
#[derive(Clone, Debug, Default)]
pub struct PageData { pub geom: Geom, pub chars: Vec<Ch>, pub links: Vec<Link>, pub annots: Vec<Annot>, pub widgets: Vec<Widget> }

#[derive(Clone, Debug)]
pub struct Mark { pub title: String, pub to: Option<Target>, pub kids: Vec<Mark> }
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub sizes: Vec<(f32, f32)>, pub marks: Vec<Mark>, pub modified: bool,
    pub undo: Option<String>, pub redo: Option<String>,
    pub encrypted: bool, pub perms: u32, pub signatures: usize, pub version: i32, pub bytes: usize,
}
impl Info {
    pub fn can(&self, bit: u32) -> bool { !self.encrypted || self.perms & bit != 0 }
}
pub const PERM_PRINT: u32 = 4;
pub const PERM_MODIFY: u32 = 8;
pub const PERM_COPY: u32 = 16;
pub const PERM_ANNOT: u32 = 32;
pub const PERM_FORM: u32 = 256;
pub const PERM_ASSEMBLE: u32 = 1024;

struct State { label: String, bytes: Arc<Vec<u8>>, ver: u64, password: String }

pub struct Doc {
    pub h: H, pub form: H, info: Box<FormInfo>,
    data: Arc<Vec<u8>>, fresh: bool,
    pub password: String,
    lru: Vec<i32>,
    undo: Vec<State>, redo: Vec<State>, ver: u64, saved: u64,
    pub fonts: HashMap<String, H>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OpenErr { Password, Other(String) }

unsafe extern "C" fn cb_none1(_: *mut FormInfo, _: H, _: f64, _: f64, _: f64, _: f64) {}
unsafe extern "C" fn cb_cursor(_: *mut FormInfo, _: c_int) {}
unsafe extern "C" fn cb_timer(_: *mut FormInfo, _: c_int, _: *mut c_void) -> c_int { 1 }
unsafe extern "C" fn cb_time(_: *mut FormInfo) -> SysTime { SysTime::default() }
unsafe extern "C" fn cb_change(_: *mut FormInfo) {}
unsafe extern "C" fn cb_page(i: *mut FormInfo, _: H, n: c_int) -> H { unsafe { (&(*i).pages).get(&n).copied().unwrap_or(NULL) } }
unsafe extern "C" fn cb_cur(_: *mut FormInfo, _: H) -> H { NULL }
unsafe extern "C" fn cb_rot(_: *mut FormInfo, _: H) -> c_int { 0 }
unsafe extern "C" fn cb_named(_: *mut FormInfo, _: *const std::ffi::c_char) {}
unsafe extern "C" fn cb_focus(_: *mut FormInfo, _: *const u16, _: UL, _: c_int) {}
unsafe extern "C" fn cb_goto(_: *mut FormInfo, _: c_int, _: c_int, _: *mut f32, _: c_int) {}
unsafe extern "C" fn cb_write(w: *mut FileWrite, d: *const c_void, n: UL) -> c_int {
    unsafe { (&mut (*w).out).extend_from_slice(std::slice::from_raw_parts(d as *const u8, n as usize)); }
    1
}

fn open_raw(data: &[u8], pw: &str) -> Result<H, OpenErr> {
    let cpw = CString::new(pw).map_err(|_| OpenErr::Password)?;
    let h = unsafe { FPDF_LoadMemDocument64(data.as_ptr(), data.len(), cpw.as_ptr()) };
    if !h.is_null() { return Ok(h); }
    Err(match unsafe { FPDF_GetLastError() } {
        4 => OpenErr::Password,
        5 => OpenErr::Other("This file uses a kind of protection that isn't supported.".into()),
        _ => OpenErr::Other("This file isn't a PDF, or it is too damaged to open.".into()),
    })
}

impl Doc {
    pub fn open(data: Vec<u8>, pw: &str) -> Result<Doc, OpenErr> {
        let data = Arc::new(data);
        let h = open_raw(&data, pw)?;
        if unsafe { FPDF_GetPageCount(h) } < 1 { unsafe { FPDF_CloseDocument(h) }; return Err(OpenErr::Other("This PDF has no pages.".into())); }
        let mut d = Doc { h, form: NULL, info: new_form_info(), data, fresh: true, password: pw.into(), lru: vec![], undo: vec![], redo: vec![], ver: 1, saved: 1, fonts: HashMap::new() };
        d.init_form();
        Ok(d)
    }
    /// Wrap a freshly built PDFium document (merge, extract, blank, from images).
    pub fn from_handle(h: H) -> Res<Doc> {
        let bytes = save_handle(h, 8);
        unsafe { FPDF_CloseDocument(h) };
        Doc::open(bytes?, "").map_err(|e| format!("{e:?}"))
    }
    fn init_form(&mut self) {
        unsafe {
            self.form = FPDFDOC_InitFormFillEnvironment(self.h, &mut *self.info);
            FPDF_SetFormFieldHighlightColor(self.form, 0, 0xef8d5b); // blue: we render in RGBA, PDFium assumes BGRA
            FPDF_SetFormFieldHighlightAlpha(self.form, 45);
        }
    }
    fn close(&mut self) {
        unsafe {
            FORM_ForceToKillFocus(self.form);
            for (_, p) in self.info.pages.drain() { FORM_OnBeforeClosePage(p, self.form); FPDF_ClosePage(p); }
            self.lru.clear();
            self.fonts.clear();
            FPDFDOC_ExitFormFillEnvironment(self.form);
            FPDF_CloseDocument(self.h);
        }
    }
    fn reload(&mut self, data: Arc<Vec<u8>>) -> Res<()> {
        let h = open_raw(&data, &self.password).map_err(|e| format!("Couldn't reopen the edited document ({e:?})."))?;
        self.close();
        self.h = h;
        self.info = new_form_info();
        self.data = data;
        self.fresh = true;
        self.init_form();
        Ok(())
    }
    /// Swap in rewritten bytes (from a structural edit).
    pub fn replace(&mut self, bytes: Vec<u8>) -> Res<()> { self.reload(Arc::new(bytes)) }
    pub fn count(&self) -> usize { unsafe { FPDF_GetPageCount(self.h) as usize } }
    pub fn page(&mut self, i: usize) -> Res<H> {
        let i = i as i32;
        if let Some(p) = self.info.pages.get(&i).copied() {
            self.lru.retain(|x| *x != i);
            self.lru.push(i);
            return Ok(p);
        }
        let p = unsafe { FPDF_LoadPage(self.h, i) };
        if p.is_null() { return Err(format!("Page {} is damaged and can't be read.", i + 1)); }
        self.info.pages.insert(i, p);
        unsafe { FORM_OnAfterLoadPage(p, self.form) };
        self.lru.push(i);
        if self.lru.len() > 12 { let old = self.lru[0]; self.close_page(old as usize); }
        Ok(p)
    }
    pub fn close_page(&mut self, i: usize) {
        if let Some(p) = self.info.pages.remove(&(i as i32)) {
            unsafe { FORM_ForceToKillFocus(self.form); FORM_OnBeforeClosePage(p, self.form); FPDF_ClosePage(p) };
            self.lru.retain(|x| *x != i as i32);
        }
    }
    /// Page indexes are about to change: drop every loaded page.
    pub fn close_pages(&mut self) { for i in self.lru.clone() { self.close_page(i as usize); } }

    pub fn encrypted(&self) -> bool { unsafe { FPDF_GetSecurityHandlerRevision(self.h) >= 0 } }
    pub fn bytes(&mut self) -> Res<Arc<Vec<u8>>> {
        if !self.fresh {
            self.data_after_edit()?;
        }
        Ok(self.data.clone())
    }
    fn data_after_edit(&mut self) -> Res<()> {
        // The live handle still reads from the old buffer, so the new bytes need their own reload.
        let b = save_handle(self.h, 8)?;
        self.reload(Arc::new(b))
    }
    pub fn bytes_unprotected(&mut self) -> Res<Vec<u8>> { save_handle(self.h, 4 | 8) }

    /// Run an undoable change. On error the document is put back exactly as it was.
    pub fn edit<T>(&mut self, label: &str, f: impl FnOnce(&mut Doc) -> Res<T>) -> Res<T> {
        let before = self.bytes()?;
        let (ver, password) = (self.ver, self.password.clone());
        self.fresh = false;
        match f(self) {
            Ok(v) => {
                self.undo.push(State { label: label.into(), bytes: before, ver, password });
                self.redo.clear();
                self.ver = next_ver();
                let mut total = 0;
                let keep = self.undo.iter().rev().take_while(|s| { total += s.bytes.len(); total < 600 << 20 }).count().max(1);
                self.undo.drain(..self.undo.len() - keep);
                Ok(v)
            }
            Err(e) => { self.password = password; self.reload(before)?; Err(e) }
        }
    }
    pub fn step(&mut self, back: bool) -> Res<bool> {
        let from = if back { &mut self.undo } else { &mut self.redo };
        let Some(s) = from.pop() else { return Ok(false) };
        let now = State { label: s.label.clone(), bytes: self.bytes()?, ver: self.ver, password: self.password.clone() };
        if back { self.redo.push(now) } else { self.undo.push(now) }
        self.ver = s.ver;
        self.password = s.password;
        self.reload(s.bytes)?;
        Ok(true)
    }
    /// Write to disk through a temporary file, so a crash can't leave a half-written PDF.
    pub fn save(&mut self, path: &std::path::Path) -> Res<()> {
        let b = self.bytes()?;
        write_safely(path, &b)?;
        self.saved = self.ver;
        Ok(())
    }
    pub fn mark_unsaved(&mut self) { self.saved = 0; }
    /// The front end wrote the bytes somewhere itself.
    pub fn mark_saved(&mut self) { self.saved = self.ver; }

    pub fn geom(&mut self, i: usize) -> Res<Geom> {
        let p = self.page(i)?;
        let mut r = RectF::default();
        unsafe { FPDF_GetPageBoundingBox(p, &mut r) };
        Ok(Geom { bx: R { l: r.left, b: r.bottom.min(r.top), r: r.right, t: r.top.max(r.bottom) }, rot: unsafe { FPDFPage_GetRotation(p) } })
    }
    pub fn info(&mut self) -> Info {
        let n = self.count();
        let sizes = (0..n).map(|i| {
            let mut s = SizeF::default();
            unsafe { FPDF_GetPageSizeByIndexF(self.h, i as i32, &mut s) };
            if s.w > 0.5 && s.h > 0.5 { (s.w, s.h) } else { (612., 792.) }
        }).collect();
        let mut v = 0;
        unsafe { FPDF_GetFileVersion(self.h, &mut v) };
        let mut budget = 20000;
        Info {
            sizes, marks: self.marks(NULL, 0, &mut budget), modified: self.ver != self.saved,
            undo: self.undo.last().map(|s| s.label.clone()), redo: self.redo.last().map(|s| s.label.clone()),
            encrypted: self.encrypted(), perms: unsafe { FPDF_GetDocPermissions(self.h) } as u32,
            signatures: unsafe { FPDF_GetSignatureCount(self.h) }.max(0) as usize, version: v, bytes: self.data.len(),
        }
    }
    fn marks(&self, parent: H, depth: u32, budget: &mut i32) -> Vec<Mark> {
        let mut out = vec![];
        if depth > 16 { return out; }
        unsafe {
            let mut b = FPDFBookmark_GetFirstChild(self.h, parent);
            while !b.is_null() && *budget > 0 {
                *budget -= 1;
                let title = read_wide(|p, n| FPDFBookmark_GetTitle(b, p as H, n));
                let dest = FPDFBookmark_GetDest(self.h, b);
                let to = self.target(dest, FPDFBookmark_GetAction(b));
                out.push(Mark { title, to, kids: self.marks(b, depth + 1, budget) });
                b = FPDFBookmark_GetNextSibling(self.h, b);
            }
        }
        out
    }
    unsafe fn target(&self, dest: H, action: H) -> Option<Target> {
        unsafe {
            let mut dest = dest;
            if dest.is_null() && !action.is_null() {
                match FPDFAction_GetType(action) {
                    1 => dest = FPDFAction_GetDest(self.h, action),
                    3 => {
                        let n = FPDFAction_GetURIPath(self.h, action, NULL, 0) as usize;
                        let mut b = vec![0u8; n];
                        FPDFAction_GetURIPath(self.h, action, b.as_mut_ptr() as H, n as UL);
                        b.pop();
                        return Some(Target::Uri(String::from_utf8_lossy(&b).into_owned()));
                    }
                    _ => {}
                }
            }
            if dest.is_null() { return None; }
            let p = FPDFDest_GetDestPageIndex(self.h, dest);
            if p < 0 { return None; }
            let (mut hx, mut hy, mut hz, mut x, mut y, mut z) = (0, 0, 0, 0., 0., 0.);
            FPDFDest_GetLocationInPage(dest, &mut hx, &mut hy, &mut hz, &mut x, &mut y, &mut z);
            Some(Target::Page(p as usize, (hy != 0).then_some(y)))
        }
    }

    /// Extract a page's text. PDFium only gets reading order right when the page's rotation agrees
    /// with the direction the text runs, so line them up for the duration of the call.
    pub fn text_page(&mut self, i: usize) -> Res<H> {
        let p = self.page(i)?;
        unsafe {
            let t = FPDFText_LoadPage(p);
            if t.is_null() { return Ok(t); }
            let mut votes = [0; 4];
            for k in 0..FPDFText_CountChars(t).min(200) { if FPDFText_IsGenerated(t, k) != 1 { votes[(FPDFText_GetCharAngle(t, k) / std::f32::consts::FRAC_PI_2).round() as i32 as usize & 3] += 1; } }
            let best = (4 - (0..4).max_by_key(|q| votes[*q]).unwrap() as i32) % 4; // angles are clockwise
            let rot = FPDFPage_GetRotation(p);
            if votes.iter().all(|v| *v == 0) || best == rot { return Ok(t); }
            FPDFText_ClosePage(t);
            FPDFPage_SetRotation(p, best);
            let t = FPDFText_LoadPage(p);
            FPDFPage_SetRotation(p, rot);
            Ok(t)
        }
    }

    pub fn page_data(&mut self, i: usize) -> Res<PageData> {
        let geom = self.geom(i)?;
        let p = self.page(i)?;
        let mut d = PageData { geom, ..Default::default() };
        unsafe {
            let t = self.text_page(i)?;
            if !t.is_null() {
                let n = FPDFText_CountChars(t).max(0);
                d.chars.reserve(n as usize);
                for k in 0..n {
                    let c = char::from_u32(FPDFText_GetUnicode(t, k)).unwrap_or('\u{fffd}');
                    let mut b = RectF::default();
                    FPDFText_GetLooseCharBox(t, k, &mut b);
                    d.chars.push(Ch { c, r: R::new((b.left, b.bottom), (b.right, b.top)), gen_: FPDFText_IsGenerated(t, k) == 1 });
                }
                let wl = FPDFLink_LoadWebLinks(t);
                if !wl.is_null() {
                    for k in 0..FPDFLink_CountWebLinks(wl) {
                        let n = FPDFLink_GetURL(wl, k, std::ptr::null_mut(), 0);
                        let mut b = vec![0u16; n.max(1) as usize];
                        FPDFLink_GetURL(wl, k, b.as_mut_ptr(), n);
                        let url = String::from_utf16_lossy(&b).trim_end_matches('\0').to_string();
                        for j in 0..FPDFLink_CountRects(wl, k) {
                            let (mut l, mut tp, mut r, mut bt) = (0., 0., 0., 0.);
                            FPDFLink_GetRect(wl, k, j, &mut l, &mut tp, &mut r, &mut bt);
                            d.links.push(Link { r: R::new((l as f32, bt as f32), (r as f32, tp as f32)), to: Target::Uri(url.clone()) });
                        }
                    }
                    FPDFLink_CloseWebLinks(wl);
                }
                FPDFText_ClosePage(t);
            }
            let (mut pos, mut l) = (0, NULL);
            while FPDFLink_Enumerate(p, &mut pos, &mut l) != 0 {
                let mut r = RectF::default();
                FPDFLink_GetAnnotRect(l, &mut r);
                if let Some(to) = self.target(FPDFLink_GetDest(self.h, l), FPDFLink_GetAction(l)) {
                    d.links.push(Link { r: R::new((r.left, r.bottom), (r.right, r.top)), to });
                }
            }
            for k in 0..FPDFPage_GetAnnotCount(p) {
                let a = FPDFPage_GetAnnot(p, k);
                if a.is_null() { continue; }
                match FPDFAnnot_GetSubtype(a) {
                    0 | 2 | 16 => {}
                    20 => if let Some(w) = self.widget(a, k as usize) { d.widgets.push(w) },
                    s => d.annots.push(read_annot(a, k as usize, s)),
                }
                FPDFPage_CloseAnnot(a);
            }
        }
        Ok(d)
    }
    /// Just the comments on a page, without the cost of its text.
    pub fn annots(&mut self, i: usize) -> Res<Vec<Annot>> {
        let p = self.page(i)?;
        let mut v = vec![];
        unsafe { for k in 0..FPDFPage_GetAnnotCount(p) {
            let a = FPDFPage_GetAnnot(p, k);
            if a.is_null() { continue; }
            let s = FPDFAnnot_GetSubtype(a);
            if !matches!(s, 0 | 2 | 16 | 20) { v.push(read_annot(a, k as usize, s)); }
            FPDFPage_CloseAnnot(a);
        } }
        Ok(v)
    }
    unsafe fn widget(&self, a: H, idx: usize) -> Option<Widget> {
        unsafe {
            let f = self.form;
            let kind = match FPDFAnnot_GetFormFieldType(f, a) { 1 => WK::Button, 2 => WK::Check, 3 => WK::Radio, 4 => WK::Combo, 5 => WK::List, 6 => WK::Text, 7 => WK::Sign, _ => return None };
            if FPDFAnnot_GetFlags(a) & 2 != 0 { return None; }
            let fl = FPDFAnnot_GetFormFieldFlags(f, a);
            let options = if matches!(kind, WK::Combo | WK::List) {
                (0..FPDFAnnot_GetOptionCount(f, a).max(0)).map(|i| read_wide(|b, n| FPDFAnnot_GetOptionLabel(f, a, i, b, n))).collect()
            } else { vec![] };
            Some(Widget {
                idx, kind, r: annot_rect(a), options,
                name: read_wide(|b, n| FPDFAnnot_GetFormFieldName(f, a, b, n)),
                value: read_wide(|b, n| FPDFAnnot_GetFormFieldValue(f, a, b, n)),
                on: FPDFAnnot_IsChecked(f, a) != 0, readonly: fl & 1 != 0, multiline: fl & (1 << 12) != 0, password: fl & (1 << 13) != 0,
            })
        }
    }

    pub fn meta(&self, tag: &str) -> String {
        let t = CString::new(tag).unwrap();
        read_wide(|b, n| unsafe { FPDF_GetMetaText(self.h, t.as_ptr(), b as H, n) })
    }

    /// Render part of a page. `stop` is polled during long renders; returning true abandons it.
    pub fn render(&mut self, w: &Want, stop: Option<&dyn Fn() -> bool>) -> Res<Option<Rendered>> {
        let p = self.page(w.page)?;
        let [cx, cy, cw, ch] = w.clip;
        if cw < 1 || ch < 1 || cw as i64 * ch as i64 > 1 << 28 { return Err("bad render size".into()); }
        let mut px = vec![Color32::WHITE; (cw * ch) as usize];
        unsafe {
            let b = FPDFBitmap_CreateEx(cw, ch, 4, px.as_mut_ptr() as H, cw * 4);
            if b.is_null() { return Err("out of memory".into()); }
            let flags = 0x01 | 0x10;
            let mut pause = Pause { version: 1, need: cb_pause, user: &stop as *const _ as *mut c_void };
            let mut st = FPDF_RenderPageBitmap_Start(b, p, -cx, -cy, w.full[0], w.full[1], w.turn, flags, &mut pause);
            let mut dropped = false;
            while st == 1 {
                if stop.is_some_and(|f| f()) { dropped = true; break; }
                pause.need = cb_pause_after;
                st = FPDF_RenderPage_Continue(p, &mut pause);
            }
            FPDF_RenderPage_Close(p);
            FPDF_SetFormFieldHighlightAlpha(self.form, if w.doc == 0 { 0 } else { 45 });
            if !dropped { FPDF_FFLDraw(self.form, b, p, -cx, -cy, w.full[0], w.full[1], w.turn, flags); }
            FPDFBitmap_Destroy(b);
            if dropped { return Ok(None); }
        }
        if w.night {
            for c in &mut px {
                let [r, g, b, _] = c.to_array();
                // Halfway between flipping lightness (keeps hue) and flipping brightness (keeps blue links readable).
                let luma = (r as i32 * 54 + g as i32 * 183 + b as i32 * 19) >> 8;
                let k = (255 - r.max(g).max(b) as i32 - r.min(g).min(b) as i32 + 255 - 2 * luma) / 2;
                let f = |v: u8| (22 + (v as i32 + k).clamp(0, 255) * 210 / 255) as u8; // soft dark, hue kept
                *c = Color32::from_rgb(f(r), f(g), f(b));
            }
        }
        Ok(Some(Rendered { want: w.clone(), size: [cw as usize, ch as usize], pixels: px }))
    }
    /// Whole page at a given resolution, for export, OCR and thumbnails.
    pub fn image(&mut self, page: usize, dpi: f32, max_side: i32) -> Res<Rendered> {
        let (w, h) = self.geom(page)?.size();
        let s = (dpi / 72.).min(max_side as f32 / w.max(h));
        let full = [((w * s) as i32).max(1), ((h * s) as i32).max(1)];
        self.render(&Want { doc: 0, page, rev: 0, full, clip: [0, 0, full[0], full[1]], turn: 0, night: false, thumb: false }, None)?.ok_or("cancelled".into())
    }
    pub fn find(&mut self, page: usize, q: &str, case: bool, word: bool) -> Vec<(usize, usize)> {
        let (q, mut out) = (wide(q), vec![]);
        let Ok(t) = self.text_page(page) else { return out };
        unsafe {
            if t.is_null() { return out; }
            let s = FPDFText_FindStart(t, q.as_ptr(), case as UL | (word as UL) << 1, 0);
            while FPDFText_FindNext(s) != 0 && out.len() < 5000 {
                out.push((FPDFText_GetSchResultIndex(s) as usize, FPDFText_GetSchCount(s) as usize));
            }
            FPDFText_FindClose(s);
            FPDFText_ClosePage(t);
        }
        out
    }
}
impl Drop for Doc { fn drop(&mut self) { self.close(); } }

unsafe extern "C" fn cb_pause(_: *mut Pause) -> c_int { 1 }
/// After the first slice, only pause when someone wants to abandon the render.
unsafe extern "C" fn cb_pause_after(p: *mut Pause) -> c_int {
    unsafe { let f = &*((*p).user as *const Option<&dyn Fn() -> bool>); f.is_some_and(|f| f()) as c_int }
}
fn next_ver() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(2);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}
fn new_form_info() -> Box<FormInfo> {
    Box::new(FormInfo {
        version: 1, release: None, invalidate: Some(cb_none1), sel_rect: Some(cb_none1), set_cursor: Some(cb_cursor), set_timer: Some(cb_timer),
        kill_timer: Some(cb_cursor), local_time: Some(cb_time), on_change: Some(cb_change), get_page: Some(cb_page), cur_page: Some(cb_cur),
        rotation: Some(cb_rot), named: Some(cb_named), focus: Some(cb_focus), uri: Some(cb_named), goto: Some(cb_goto), js: NULL, rest: [0; 24], pages: HashMap::new(),
    })
}
pub fn save_handle(h: H, flags: u32) -> Res<Vec<u8>> {
    let mut w = FileWrite { version: 1, write: cb_write, out: Vec::new() };
    if unsafe { FPDF_SaveAsCopy(h, &mut w, flags as UL) } == 0 { return Err("The PDF engine couldn't write this document.".into()); }
    Ok(w.out)
}
pub fn write_safely(path: &std::path::Path, b: &[u8]) -> Res<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".saving");
    let tmp = std::path::PathBuf::from(tmp);
    let r = std::fs::write(&tmp, b).and_then(|_| std::fs::rename(&tmp, path));
    r.map_err(|e| { let _ = std::fs::remove_file(&tmp); format!("Couldn't save {}: {e}", path.display()) })
}
pub fn annot_rect(a: H) -> R {
    let mut r = RectF::default();
    unsafe { FPDFAnnot_GetRect(a, &mut r) };
    R::new((r.left, r.bottom), (r.right, r.top))
}
pub fn annot_str(a: H, k: &std::ffi::CStr) -> String { read_wide(|b, n| unsafe { FPDFAnnot_GetStringValue(a, k.as_ptr(), b, n) }) }
unsafe fn read_annot(a: H, idx: usize, sub: c_int) -> Annot {
    unsafe {
        let tag = annot_str(a, c"QuireKind");
        let kind = match sub {
            1 => AK::Note, 5 => AK::Rect, 6 => AK::Oval, 9 => AK::Highlight, 10 => AK::Underline, 11 => AK::Squiggly, 12 => AK::Strike, 15 => AK::Ink,
            13 if tag.starts_with("text") => AK::Text, 13 => AK::Stamp, _ => AK::Other,
        };
        let col = |ty| { let (mut r, mut g, mut b, mut al) = (0, 0, 0, 0); (FPDFAnnot_GetColor(a, ty, &mut r, &mut g, &mut b, &mut al) != 0).then_some([r as u8, g as u8, b as u8, al as u8]) };
        // PDFium refuses to report colours once an appearance exists, so our own annotations carry a copy.
        let style: Vec<f32> = annot_str(a, c"QuireStyle").split(' ').filter_map(|v| v.parse().ok()).collect();
        let st = |i: usize| [style[i] as u8, style[i + 1] as u8, style[i + 2] as u8, style[i + 3] as u8];
        let (color, fill, width) = if style.len() >= 9 { (st(0), (style[7] > 0.).then(|| st(4)), style[8]) } else {
            let (mut h, mut v, mut w) = (0., 0., 1.);
            FPDFAnnot_GetBorder(a, &mut h, &mut v, &mut w);
            (col(0).unwrap_or([255, 209, 71, 255]), if matches!(sub, 5 | 6) && FPDFAnnot_HasKey(a, c"IC".as_ptr()) != 0 { col(1) } else { None }, w)
        };
        let quads = (0..FPDFAnnot_CountAttachmentPoints(a)).filter_map(|i| {
            let mut q = Quad::default();
            (FPDFAnnot_GetAttachmentPoints(a, i, &mut q) != 0).then(|| R::new((q.x1.min(q.x3), q.y1.min(q.y3)), (q.x2.max(q.x4), q.y1.max(q.y3))))
        }).collect();
        let ink = if sub == 15 { (0..FPDFAnnot_GetInkListCount(a)).map(|i| {
            let n = FPDFAnnot_GetInkListPath(a, i, std::ptr::null_mut(), 0);
            let mut b = vec![PointF::default(); n as usize];
            FPDFAnnot_GetInkListPath(a, i, b.as_mut_ptr(), n);
            b.iter().map(|p| (p.x, p.y)).collect()
        }).collect() } else { vec![] };
        Annot { idx, kind, r: annot_rect(a), color, fill, width, text: annot_str(a, c"Contents"), author: annot_str(a, c"T"), tag, quads, ink }
    }
}

/// A search match: character range on the page, and the words around it for the results list.
#[derive(Clone)]
pub struct Hit { pub at: usize, pub len: usize, pub around: (String, String, String) }
pub struct Search { pub doc: u64, pub id: u64, pub q: String, pub case: bool, pub word: bool, pub next: usize }
pub struct Engine {
    pub docs: HashMap<u64, Doc>, pub search: Option<Search>,
    pub on_hits: Box<dyn Fn(u64, usize, Vec<Hit>, bool) + Send>,
}
impl Engine {
    pub fn doc(&mut self, id: u64) -> Res<&mut Doc> { self.docs.get_mut(&id).ok_or_else(|| "That document is closed.".into()) }
}

/// Where the PDF engine library lives next to (or inside) the app.
pub fn dll_path() -> std::path::PathBuf {
    if cfg!(target_os = "android") { return "libpdfium.so".into(); } // the system loader finds it in the APK
    let exe = std::env::current_exe().unwrap_or_default();
    let dir = exe.parent().map(Into::into).unwrap_or(std::path::PathBuf::new());
    let here = if cfg!(target_os = "macos") { dir.join("../Frameworks/libpdfium.dylib") } else if cfg!(windows) { dir.join("pdfium.dll") } else { dir.join("libpdfium.so") };
    if here.exists() { here } else { std::env::var_os("QUIRE_PDFIUM").map(Into::into).unwrap_or(here) }
}

#[derive(Clone)]
pub struct Handle { jobs: Sender<Job>, pub wants: Arc<Mutex<Vec<Want>>> }
impl Handle {
    pub fn run(&self, f: impl FnOnce(&mut Engine) + Send + 'static) { let _ = self.jobs.send(Box::new(f)); }
    /// Replace the render wish-list, most urgent first.
    pub fn want(&self, w: Vec<Want>) {
        let mut g = self.wants.lock().unwrap();
        if *g != w { let wake = !w.is_empty(); *g = w; drop(g); if wake { self.run(|_| {}); } }
    }
}

pub fn start(on_render: impl Fn(Rendered) + Send + 'static, on_hits: impl Fn(u64, usize, Vec<Hit>, bool) + Send + 'static, on_fatal: impl Fn(String) + Send + 'static) -> Handle {
    let (tx, rx) = unbounded::<Job>();
    let wants = Arc::new(Mutex::new(Vec::new()));
    let h = Handle { jobs: tx, wants: wants.clone() };
    std::thread::Builder::new().name("pdf-engine".into()).stack_size(16 << 20).spawn(move || {
        if let Err(e) = load(&dll_path()) { on_fatal(format!("The PDF engine (pdfium.dll) couldn't be loaded.\n{e}")); return; }
        worker(rx, wants, on_render, on_hits);
    }).unwrap();
    h
}
fn worker(rx: Receiver<Job>, wants: Arc<Mutex<Vec<Want>>>, on_render: impl Fn(Rendered), on_hits: impl Fn(u64, usize, Vec<Hit>, bool) + Send + 'static) {
    let mut e = Engine { docs: HashMap::new(), search: None, on_hits: Box::new(on_hits) };
    loop {
        match rx.try_recv() { Ok(j) => { guarded(|| j(&mut e)); continue; } Err(TryRecvError::Disconnected) => return, Err(_) => {} }
        let next = { let g = wants.lock().unwrap(); if g.is_empty() { None } else { Some(g[0].clone()) } };
        if let Some(w) = next {
            let stale = || !wants.lock().unwrap().contains(&w);
            // Deliver before crossing it off, so the UI never asks for the same thing twice. An empty picture means "can't be shown".
            let mut r = None;
            guarded(|| r = e.docs.get_mut(&w.doc).map(|d| d.render(&w, Some(&stale))));
            match r { Some(Ok(Some(r))) => on_render(r), Some(Ok(None)) => {} _ => on_render(Rendered { want: w.clone(), size: [0, 0], pixels: vec![] }) }
            wants.lock().unwrap().retain(|x| x != &w);
            continue;
        }
        if let Some(mut s) = e.search.take() {
            let Some(d) = e.docs.get_mut(&s.doc) else { continue };
            let n = d.count();
            if s.next < n {
                let found = d.find(s.next, &s.q, s.case, s.word);
                let chars: Vec<char> = if found.is_empty() { vec![] } else { d.page_data(s.next).map(|p| p.chars.iter().map(|c| c.c).collect()).unwrap_or_default() };
                let cut = |a: usize, b: usize| chars[a.min(chars.len())..b.min(chars.len()).max(a.min(chars.len()))].iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
                let hits = found.into_iter().map(|(at, len)| Hit { at, len, around: (cut(at.saturating_sub(28), at), cut(at, at + len), cut(at + len, at + len + 44)) }).collect();
                (e.on_hits)(s.id, s.next, hits, s.next + 1 == n);
                s.next += 1;
                e.search = Some(s);
            }
            continue;
        }
        match rx.recv() { Ok(j) => guarded(|| j(&mut e)), Err(_) => return }
    }
}
/// A bug in one operation must not take the engine (and every open document) down with it.
fn guarded(f: impl FnOnce()) { let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)); }
