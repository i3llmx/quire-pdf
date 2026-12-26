//! The application: open documents, background jobs, toolbars and shortcuts.
use crate::dialogs::Dlg;
use crate::edit::{Picture, Spec};
use crate::engine::*;
use crate::fonts::Style;
use crate::geom::R;
use crate::settings::{Settings, Sig};
use crate::tab::*;
use crate::theme::{self, tool};
use crate::{icons, panels, shell, view};
use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui::{self, *};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub type Reply = Box<dyn FnOnce(&mut App) + Send>;
pub struct App {
    pub ctx: Context, pub eng: Handle, pub tx: Sender<Reply>, rx: Receiver<Reply>,
    pub tabs: Vec<Tab>, pub cur: usize, next_id: u64, pub set: Settings, pub wants: Vec<Want>, pub later: Vec<Want>,
    pub toasts: Vec<(String, f64, Option<PathBuf>)>, pub dlg: Option<Dlg>, page_fonts: HashMap<String, u64>, pub full: bool, flip: f64,
    pub opening: usize, pub recover: Vec<(PathBuf, String)>, last_backup: f64, pub quit: bool, dark: Option<bool>, pub started: std::time::Instant, pub first_paint: bool, pub focus_search: bool, pub is_default: bool,
}

/// Work begun before the window exists: creating the window takes longer than opening most PDFs,
/// so the engine starts on the files straight away.
pub struct Boot { eng: Handle, tx: Sender<Reply>, rx: Receiver<Reply>, ctx: Arc<std::sync::OnceLock<Context>>, rest: Vec<PathBuf>, opening: usize }
type Opened = Result<Info, (bool, Option<Vec<u8>>, String)>;
fn open_in(e: &mut Engine, id: u64, b: Vec<u8>, pw: &str, recovered: bool) -> Opened {
    match Doc::open(b.clone(), pw) {
        Ok(mut d) => { if recovered { d.mark_unsaved(); } let i = d.info(); e.docs.insert(id, d); Ok(i) }
        Err(OpenErr::Password) => Err((!pw.is_empty(), Some(b), String::new())),
        Err(OpenErr::Other(s)) => Err((false, None, s)),
    }
}
fn read_file(p: &Path) -> Res<Vec<u8>> { std::fs::read(p).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "This file has been moved or deleted.".to_string() } else { e.to_string() }) }
pub fn boot(files: Vec<String>) -> Boot {
    let (tx, rx) = unbounded::<Reply>();
    let ctx: Arc<std::sync::OnceLock<Context>> = Default::default();
    let send = || { let (c, t) = (ctx.clone(), tx.clone()); move |r: Reply| { let _ = t.send(r); if let Some(c) = c.get() { c.request_repaint(); } } };
    let (a, b, c) = (send(), send(), send());
    let eng = start(
        move |r| a(Box::new(move |app| app.rendered(r))),
        move |id, page, hits, done| b(Box::new(move |app| app.hits(id, page, hits, done))),
        move |e| c(Box::new(move |app| app.dlg = Some(Dlg::Error("Quire can't start".into(), e)))),
    );
    let (early, rest): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().map(PathBuf::from).partition(|p| !is_image(p));
    let opening = early.len();
    for (k, p) in early.into_iter().enumerate() {
        let (id, s) = (FIRST_IDS + k as u64, send());
        eng.run(move |e| { let r = read_file(&p).map_err(|m| (false, None, m)).and_then(|b| open_in(e, id, b, "", false)); s(Box::new(move |app| app.opened(id, Some(p), String::new(), false, r))); });
    }
    Boot { eng, tx, rx, ctx, rest, opening }
}
const FIRST_IDS: u64 = 1 << 32; // clear of the ids handed out later

impl App {
    pub fn new(cc: &eframe::CreationContext, boot: Boot, started: std::time::Instant) -> App {
        theme::install(&cc.egui_ctx);
        let Boot { eng, tx, rx, ctx, rest, opening } = boot;
        let _ = ctx.set(cc.egui_ctx.clone());
        let send = |ctx: &Context, tx: &Sender<Reply>| { let (c, t) = (ctx.clone(), tx.clone()); move |r: Reply| { let _ = t.send(r); c.request_repaint(); } };
        let mut app = App { ctx: cc.egui_ctx.clone(), eng, tx, rx, tabs: vec![], cur: 0, next_id: 1, set: Settings::load(), wants: vec![], later: vec![], toasts: vec![], dlg: None, page_fonts: HashMap::new(), full: false, flip: 0.,
            opening, recover: vec![], last_backup: 0., quit: false, dark: None, started, first_paint: false, focus_search: false, is_default: true };
        for f in rest { app.open(f); }
        let s = send(&cc.egui_ctx, &app.tx);
        shell::listen(move |files| s(Box::new(move |app| {
            app.ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            app.ctx.send_viewport_cmd(ViewportCommand::Focus);
            for f in files.into_iter().filter(|f| f != "--focus") { app.open(PathBuf::from(f)); }
        })));
        let ctx = cc.egui_ctx.clone();
        shell::on_quit(move || { ctx.send_viewport_cmd(ViewportCommand::Close); ctx.request_repaint(); });
        // Slow, optional start-up checks happen off the UI thread.
        let s = send(&cc.egui_ctx, &app.tx);
        std::thread::spawn(move || { let d = shell::is_default() || !shell::is_registered(); let r = find_recovery(); s(Box::new(move |app| { app.is_default = d; app.recover = r; })); });
        app
    }
    pub fn id(&mut self) -> u64 { self.next_id += 1; self.next_id }
    pub fn tab(&mut self, id: u64) -> Option<&mut Tab> { self.tabs.iter_mut().find(|t| t.id == id) }
    pub fn toast(&mut self, s: String) { let t = self.ctx.input(|i| i.time); self.toasts.retain(|x| x.0 != s); self.toasts.push((s, t, None)); }
    pub fn toast_file(&mut self, s: String, p: PathBuf) { self.toast(s); self.toasts.last_mut().unwrap().2 = Some(p); }
    pub fn fail(&mut self, title: &str, e: String) { self.dlg = Some(Dlg::Error(title.into(), e)); }
    pub fn page_flip_ok(&mut self, ui: &Ui) -> bool { let t = ui.input(|i| i.time); let ok = t - self.flip > 0.3; if ok { self.flip = t; } ok }

    /// Run work on the engine thread, then finish on the UI thread.
    pub fn job<T: Send + 'static>(&self, f: impl FnOnce(&mut Engine) -> T + Send + 'static, then: impl FnOnce(&mut App, T) + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.eng.run(move |e| { let v = f(e); let _ = tx.send(Box::new(move |app| then(app, v))); ctx.request_repaint(); });
    }
    /// The same for work that needn't hold up the engine.
    pub fn side<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut App, T) + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || { let v = f(); let _ = tx.send(Box::new(move |app| then(app, v))); ctx.request_repaint(); });
    }
    /// An undoable change. `page` limits what has to be redrawn.
    pub fn edit(&self, id: u64, label: &'static str, page: Option<usize>, f: impl FnOnce(&mut Doc) -> Res<()> + Send + 'static) { self.edit_then(id, label, page, f, |_| {}) }
    pub fn edit_then(&self, id: u64, label: &'static str, page: Option<usize>, f: impl FnOnce(&mut Doc) -> Res<()> + Send + 'static, then: impl FnOnce(&mut App) + Send + 'static) {
        self.job(move |e| {
            let d = e.doc(id)?;
            let perms = unsafe { crate::ffi::FPDF_GetDocPermissions(d.h) } as u32;
            let need = PERM_MODIFY | match label { "Fill in form" => PERM_FORM | PERM_ANNOT, l if l.contains("omment") || l.contains("ote") || ["Highlight", "Underline", "Strikethrough", "Squiggly", "Drawing", "Erase", "Rectangle", "Oval", "Line", "Text box", "Edit text box", "Stamp", "Signature"].contains(&l) => PERM_ANNOT, l if l.contains("page") => PERM_ASSEMBLE, _ => 0 };
            if d.encrypted() && perms & need == 0 { return Err("The author has restricted changes to this document. Reopen it with the owner password to edit it.".into()); }
            d.edit(label, f)?;
            Ok(d.info())
        }, move |app, r: Res<Info>| match r {
            Ok(i) => { if let Some(t) = app.tab(id) { t.busy = None; t.bump(page, i); } then(app) }
            Err(e) => { if let Some(t) = app.tab(id) { t.busy = None; t.repick = None; for r in &mut t.revs { *r += 1; } } app.toast(e) }
        })
    }
    pub fn step(&mut self, id: u64, back: bool) {
        self.job(move |e| { let d = e.doc(id)?; let did = d.step(back)?; Ok((did, d.info())) }, move |app, r: Res<(bool, Info)>| match r { Ok((true, i)) => { if let Some(t) = app.tab(id) { t.editing = None; t.bump(None, i); } } Ok(_) => {} Err(e) => app.toast(e) });
    }
    pub fn ask(&self, t: &mut Tab, page: usize, items: bool) {
        let rev = t.revs[page];
        let have = if items { t.items.get(&page).map(|d| d.0) } else { t.data.get(&page).map(|d| d.0) };
        if have == Some(rev) || !t.asked.insert((page, rev, items)) { return; }
        let id = t.id;
        if items { self.job(move |e| e.doc(id).and_then(|d| d.items(page)), move |app, r| if let (Ok(v), Some(t)) = (r, app.tab(id)) { t.items.insert(page, (rev, Arc::new(v))); }) }
        else { self.job(move |e| e.doc(id).and_then(|d| d.page_data(page)), move |app, r| if let (Ok(v), Some(t)) = (r, app.tab(id)) { t.data.insert(page, (rev, Arc::new(v))); }) }
    }
    fn rendered(&mut self, r: Rendered) {
        let ctx = self.ctx.clone();
        let Some(t) = self.tab(r.want.doc) else { return };
        if r.want.page >= t.n() { return; }
        let tex = (r.size[0] > 0).then(|| ctx.load_texture("page", ColorImage::new(r.size, r.pixels), TextureOptions::LINEAR));
        if r.want.thumb { t.thumbs.insert(r.want.page, Tex { want: r.want, tex }); } else { t.tex.insert(r.want.page, Tex { want: r.want, tex }); }
        if !self.first_paint { self.first_paint = true; if let Some(p) = std::env::var_os("QUIRE_TIMING") { let _ = std::fs::write(p, format!("{}", self.started.elapsed().as_millis())); } }
    }
    fn hits(&mut self, id: u64, page: usize, h: Vec<Hit>, done: bool) {
        let mut go = None;
        if let Some(t) = self.tabs.iter_mut().find(|t| t.find.id == id) {
            t.find.scanned = page + 1;
            t.find.done = done;
            if !h.is_empty() { if t.find.cur.is_none() && page >= t.page { t.find.cur = Some((page, 0)); go = Some(t.id); } t.find.hits.insert(page, h); }
            if done && t.find.cur.is_none() { if let Some(p) = t.find.hits.keys().next() { t.find.cur = Some((*p, 0)); go = Some(t.id); } }
        }
        if let Some(id) = go { self.show_hit(id); }
    }
    pub fn show_hit(&mut self, id: u64) {
        let Some(t) = self.tab(id) else { return };
        let Some((p, n)) = t.find.cur else { return };
        let at = t.find.hits.get(&p).and_then(|h| h.get(n)).map(|h| h.at);
        // The page may not be loaded yet, so ask the engine where the match sits.
        self.job(move |e| e.doc(id).and_then(|d| d.page_data(p)).ok().and_then(|d| at.and_then(|a| d.chars.get(a).map(|c| c.r.center()))), move |app, c| if let Some(t) = app.tab(id) { t.jump = Some((p, c)); });
    }
    pub fn run_search(&mut self, t: &mut Tab) {
        let id = self.id();
        t.find.id = id; t.find.hits.clear(); t.find.cur = None; t.find.scanned = 0; t.find.done = false; t.find.ran = t.find.q.clone();
        let (doc, q, case, word) = (t.id, t.find.q.clone(), t.find.case, t.find.word);
        self.eng.run(move |e| e.search = (!q.trim().is_empty()).then_some(Search { doc, id, q, case, word, next: 0 }));
    }
    pub fn open_search(&mut self, t: &mut Tab) { self.set.side = Some(3); self.focus_search = true; if !t.find.q.is_empty() { self.run_search(t); } }
    pub fn next_hit(&mut self, t: &mut Tab, back: bool) {
        let all: Vec<(usize, usize)> = t.find.hits.iter().flat_map(|(p, h)| (0..h.len()).map(move |n| (*p, n))).collect();
        if all.is_empty() { return; }
        let i = t.find.cur.and_then(|c| all.iter().position(|a| *a == c));
        let n = all.len();
        t.find.cur = Some(all[match (i, back) { (None, _) => 0, (Some(i), false) => (i + 1) % n, (Some(i), true) => (i + n - 1) % n }]);
        let id = t.id;
        let _ = self.tx.send(Box::new(move |app| app.show_hit(id)));
    }

    // ---- files ----
    pub fn open(&mut self, path: PathBuf) {
        let path = std::path::absolute(&path).unwrap_or(path);
        if let Some(i) = self.tabs.iter().position(|t| t.path.as_deref() == Some(&path)) { self.cur = i; return; }
        if is_image(&path) { return self.images_to_pdf(vec![path]); }
        self.opening += 1;
        self.side({ let p = path.clone(); move || read_file(&p) }, move |app, r| match r {
            Ok(b) => app.open_bytes(Some(path), String::new(), b, String::new(), false),
            Err(e) => { app.opening -= 1; app.set.recent.retain(|r| r.path != path); app.fail(&format!("Couldn't open {}", file_name(&path)), e); }
        });
    }
    pub fn open_bytes(&mut self, path: Option<PathBuf>, name: String, b: Vec<u8>, pw: String, recovered: bool) {
        let id = self.id();
        self.job(move |e| open_in(e, id, b, &pw, recovered), move |app, r| app.opened(id, path, name, recovered, r));
    }
    fn opened(&mut self, id: u64, path: Option<PathBuf>, name: String, recovered: bool, r: Opened) {
        self.opening = self.opening.saturating_sub(1);
        let title = path.as_deref().map(file_name).unwrap_or(name.clone());
        match r {
            Ok(i) => self.add_tab(id, path, title, i),
            Err((bad, Some(data), _)) => { self.opening += 1; self.dlg = Some(Dlg::Password { path, name, data, text: String::new(), bad, recovered }); }
            Err((_, _, e)) => { if let Some(p) = &path { self.set.recent.retain(|r| r.path != *p); } self.fail(&format!("Couldn't open {title}"), e) }
        }
    }
    pub fn add_tab(&mut self, id: u64, path: Option<PathBuf>, name: String, i: Info) {
        let mut t = Tab::new(id, path.clone(), name, i, self.set.flow);
        if let Some(p) = path {
            let page = self.set.recent.iter().find(|r| r.path == p).map_or(0, |r| r.page).min(t.n() - 1);
            if page > 0 { t.jump = Some((page, None)); }
            self.set.visited(&p, page);
        }
        self.tabs.push(t);
        self.cur = self.tabs.len() - 1;
    }
    /// Register a document built by the engine (combined, extracted, blank…) as a new unsaved tab.
    pub fn build(&mut self, name: String, f: impl FnOnce(&mut Engine) -> Res<Doc> + Send + 'static) {
        let id = self.id();
        self.opening += 1;
        self.job(move |e| { let mut d = f(e)?; d.mark_unsaved(); let i = d.info(); e.docs.insert(id, d); Ok(i) }, move |app, r: Res<Info>| { app.opening -= 1; match r { Ok(i) => app.add_tab(id, None, name, i), Err(e) => app.fail("That didn't work", e) } });
    }
    pub fn images_to_pdf(&mut self, v: Vec<PathBuf>) {
        let name = v[0].file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or("Images".into()) + ".pdf";
        self.build(name, move |_| { let p: Res<Vec<Picture>> = v.iter().map(|p| std::fs::read(p).map_err(|e| e.to_string()).and_then(|b| Picture::read(&b))).collect(); Doc::from_images(&p?) });
    }
    pub fn combine(&mut self) {
        self.pick("Choose files to combine", &[("PDFs and images", PDF_IMG)], true, |app, v| if !v.is_empty() {
            app.build("Combined.pdf".into(), move |_| {
                let mut out: Option<Doc> = None;
                for p in v {
                    let d = load_any(&p)?;
                    match &mut out { None => out = Some(d), Some(o) => { let (at, n) = (o.count(), d.count()); o.insert_from(at, &d, &(0..n).collect::<Vec<_>>())?; } }
                }
                let mut o = out.ok_or("Nothing to combine.")?;
                o.replace_self()?;
                Ok(o)
            });
        });
    }
    /// File chooser on its own thread, so the window keeps painting.
    pub fn pick(&self, title: &str, filters: &'static [(&'static str, &'static [&'static str])], many: bool, then: impl FnOnce(&mut App, Vec<PathBuf>) + Send + 'static) {
        self.side(crate::files::open(title.to_string(), filters, many), then);
    }
    pub fn pick_save(&self, name: String, ext: &'static str, dir: Option<PathBuf>, then: impl FnOnce(&mut App, PathBuf) + Send + 'static) {
        let ask = crate::files::save(name, ext, dir);
        self.side(move || ask().map(|p| if p.extension().is_none() { p.with_extension(ext) } else { p }), move |app, p| if let Some(p) = p { then(app, p) });
    }
    pub fn save(&mut self, id: u64, as_new: bool, close: bool) {
        let Some(t) = self.tab(id) else { return };
        let (signed, name, path) = (t.info.signatures > 0 && t.info.modified, t.name.clone(), t.path.clone());
        match path.clone().filter(|_| !as_new) {
            Some(p) if signed => self.dlg = Some(Dlg::confirm("This document is signed", "Saving your changes will invalidate its digital signature. To keep the signed original, save a copy instead.", "Save anyway", move |app| app.write(id, p, close))),
            Some(p) => self.write(id, p, close),
            None => { let dir = path.and_then(|p| p.parent().map(Path::to_path_buf)); self.pick_save(name, "pdf", dir, move |app, p| app.write(id, p, close)); }
        }
    }
    fn write(&mut self, id: u64, p: PathBuf, close: bool) {
        let q = p.clone();
        self.job(move |e| { let d = e.doc(id)?; d.save(&q)?; Ok(d.info()) }, move |app, r: Res<Info>| match r {
            Ok(i) => {
                if let Some(t) = app.tab(id) { t.info = i; t.name = file_name(&p); t.path = Some(p.clone()); let page = t.page; app.set.visited(&p, page); }
                forget_backup(id);
                app.toast(format!("Saved {}", file_name(&p)));
                if close { app.close(id); if app.quit && app.tabs.is_empty() { app.ctx.send_viewport_cmd(ViewportCommand::Close); } }
            }
            Err(e) => { app.quit = false; app.fail("Couldn't save", e) }
        });
    }
    pub fn ask_close(&mut self, id: u64) { let Some(t) = self.tab(id) else { return }; if t.info.modified { let n = t.name.clone(); self.dlg = Some(Dlg::Close { id, name: n }); } else { self.close(id); } }
    pub fn close(&mut self, id: u64) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        let t = self.tabs.remove(i);
        if let Some(p) = &t.path { self.set.visited(p, t.page); }
        if self.cur > i || self.cur >= self.tabs.len() { self.cur = self.cur.saturating_sub(1); }
        forget_backup(id);
        self.eng.run(move |e| { e.docs.remove(&id); if e.search.as_ref().is_some_and(|s| s.doc == id) { e.search = None; } });
    }
    fn backup(&mut self) {
        let now = self.ctx.input(|i| i.time);
        if now - self.last_backup < 45. { return; }
        self.last_backup = now;
        for t in self.tabs.iter_mut().filter(|t| t.info.modified && t.backed_up != t.gen_) {
            t.backed_up = t.gen_;
            let (id, name) = (t.id, t.name.clone());
            self.eng.run(move |e| if let Ok(b) = e.doc(id).and_then(|d| d.bytes()) { std::thread::spawn(move || { let d = recovery_dir(); let _ = std::fs::create_dir_all(&d); if write_safely(&d.join(backup_name(id) + ".pdf"), &b).is_ok() { let _ = std::fs::write(d.join(backup_name(id) + ".txt"), name); } }); });
        }
    }

    // ---- actions used by the canvas ----
    pub fn place_signature(&mut self, t: &mut Tab, i: usize, r: R, n: usize) {
        let (Some(sig), Some(d)) = (self.set.sigs.get(n).cloned(), t.page_data(i)) else { return };
        let g = d.geom;
        let (a, b) = (g.to_display((r.l, r.b)), g.to_display((r.r, r.t)));
        let (x0, y0, w, h) = (a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs());
        let mut s = spec_from(AK::Stamp, r, [18, 32, 84, 255], 1.8, &self.set.author);
        let mut img = None;
        match sig {
            Sig::Ink(v, ratio) => {
                let (w2, h2) = if w / h > ratio { (h * ratio, h) } else { (w, w / ratio) };
                let (x, y) = (x0 + (w - w2) / 2., y0 + (h - h2) / 2.);
                s.ink = v.iter().map(|l| l.iter().map(|p| g.to_page((x + p.0 * w2, y + p.1 * h2))).collect()).collect();
                s.r = g.rect_to_page((x - 2., y - 2.), (x + w2 + 2., y + h2 + 2.));
            }
            Sig::Typed(x) => { s.kind = AK::Text; s.width = 0.; s.style = Style { family: SCRIPT.into(), size: h * 0.55, color: s.color, ..Default::default() }; let tw = crate::fonts::width(&x, &s.style); if tw > w - 8. { s.style.size *= (w - 8.) / tw; } s.text = x; }
            Sig::Image(p) => match std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| Picture::read(&b)) {
                Ok(pic) => { let ratio = pic.w as f32 / pic.h as f32; let (w2, h2) = if w / h > ratio { (h * ratio, h) } else { (w, w / ratio) }; s.r = g.rect_to_page((x0, y0), (x0 + w2, y0 + h2)); img = Some(pic); }
                Err(e) => return self.toast(format!("The signature image can't be read: {e}")),
            },
        }
        t.repick = Some((i, s.r));
        t.tool = Tool::Select;
        self.edit(t.id, "Signature", Some(i), move |d| d.add_annot_with(i, &s, img.as_ref()));
    }
    pub fn replace_image(&mut self, id: u64, page: usize, idx: usize) {
        self.pick("Choose the new image", &[("Images", IMG)], false, move |app, v| if let Some(p) = v.into_iter().next() {
            app.edit(id, "Replace image", Some(page), move |d| { let pic = Picture::read(&std::fs::read(&p).map_err(|e| e.to_string())?)?; d.swap_image(page, idx, &pic) });
        });
    }
    pub fn save_picture(&mut self, id: u64, page: usize, idx: usize) {
        self.job(move |e| e.doc(id).and_then(|d| d.picture_png(page, idx)), move |app, r| match r { Ok(b) => app.pick_save("Image.png".into(), "png", None, move |app, p| match write_safely(&p, &b) { Ok(_) => app.toast_file("Image saved".into(), p), Err(e) => app.toast(e) }), Err(e) => app.toast(e) });
    }
    pub fn choose_picture(&mut self, id: u64) {
        self.pick("Choose an image to add", &[("Images", IMG)], false, move |app, v| if let Some(p) = v.into_iter().next() {
            app.side(move || std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| Picture::read(&b)), move |app, r| match r { Ok(p) => { if let Some(t) = app.tab(id) { t.picture = Some(p); t.tool = Tool::AddImage; } app.toast("Click or drag on the page to place the image.".into()) } Err(e) => app.toast(e) });
        });
    }
    pub fn dialog_crop(&mut self, t: &Tab, page: usize, r: R) { self.dlg = Some(Dlg::Crop { id: t.id, page, r, all: false }); }
    pub fn dialog_link(&mut self, id: u64, page: usize, r: R) { self.dlg = Some(Dlg::Link { id, page, r, url: "https://".into() }); }
    pub fn dialog_field(&mut self, id: u64, page: usize, r: R, n: u8) { let k = self.id(); self.dlg = Some(Dlg::Field { id, page, r, kind: n, name: format!("{} {k}", ["Text", "Notes", "Check", "Choice"][n as usize]), options: "First\nSecond".into() }); }
    pub fn dialog_mark(&mut self, id: u64, page: usize, top: f32) { self.dlg = Some(Dlg::Mark { id, page, top, title: format!("Page {}", page + 1) }); }
    /// The actual typeface for on-page editing, loaded into the UI the first time it's needed.
    pub fn page_font(&mut self, ctx: &Context, s: &Style) -> FontFamily {
        let key = format!("page:{}:{}:{}", s.family, s.bold, s.italic);
        let now = ctx.cumulative_pass_nr();
        match self.page_fonts.get(&key) {
            Some(n) if *n == u64::MAX => FontFamily::Proportional,
            Some(n) if now > *n + 1 => FontFamily::Name(key.into()),
            Some(_) => { ctx.request_repaint(); FontFamily::Proportional }
            None => {
                let f = crate::fonts::get(&s.family, s.bold, s.italic);
                self.page_fonts.insert(key.clone(), if f.is_some() { now } else { u64::MAX });
                if let Some(f) = f {
                    ctx.add_font(epaint::text::FontInsert::new(&key, FontData::from_owned(f.data.clone()), vec![epaint::text::InsertFontFamily { family: FontFamily::Name(key.clone().into()), priority: epaint::text::FontPriority::Highest }]));
                    ctx.request_repaint();
                }
                FontFamily::Proportional
            }
        }
    }
    #[cfg(target_os = "macos")]
    pub fn print(&mut self, t: &Tab, _: isize) {
        if !t.info.can(PERM_PRINT) { return self.toast("The author doesn't allow this document to be printed.".into()); }
        let (id, name) = (t.id, t.name.clone());
        let tx = self.tx.clone();
        self.job(move |e| e.doc(id).and_then(|d| d.bytes_unprotected()), move |app, r| match r {
            Ok(b) => crate::print::show(b, name, move |e| { let _ = tx.send(Box::new(move |app| app.fail("Couldn't print", e))); }),
            Err(e) => app.fail("Couldn't print", e),
        });
    }
    #[cfg(windows)]
    pub fn print(&mut self, t: &Tab, owner: isize) {
        if !t.info.can(PERM_PRINT) { return self.toast("The author doesn't allow this document to be printed.".into()); }
        let (id, n, cur, name) = (t.id, t.n(), t.page, t.name.clone());
        self.side(move || crate::print::choose(owner, n, cur), move |app, r| match r {
            Err(e) => app.fail("Couldn't print", e),
            Ok(None) => {}
            Ok(Some(p)) => match p.begin(&name) { Ok(_) => { app.toast(format!("Printing {} page{}…", p.pages.len(), if p.pages.len() == 1 { "" } else { "s" })); app.print_page(id, p, 0) } Err(e) => { p.finish(false); app.fail("Couldn't print", e) } },
        });
    }
    #[cfg(windows)]
    /// One page per job, so scrolling stays smooth during a long print.
    fn print_page(&mut self, id: u64, p: crate::print::Printer, k: usize) {
        let Some(&page) = p.pages.get(k) else { p.finish(true); return self.toast("Sent to the printer.".into()); };
        self.job(move |e| { let dpi = p.dpi.clamp(100, 300) as f32; let r = e.doc(id).and_then(|d| d.image(page, dpi, 8000)).and_then(|r| p.page(r, dpi)); (p, r) }, move |app, (p, r)| match r { Ok(_) => app.print_page(id, p, k + 1), Err(e) => { p.finish(false); app.fail("Printing stopped", e) } });
    }

    // ---- frame ----
    fn shortcuts(&mut self, ctx: &Context, frame: &eframe::Frame) {
        if self.dlg.is_some() { return; }
        let typing = ctx.egui_wants_keyboard_input() || ctx.text_edit_focused();
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        let (c, cs, none) = (Modifiers::COMMAND, Modifiers::COMMAND | Modifiers::SHIFT, Modifiers::NONE);
        if hit(c, Key::O) { self.open_dialog(); }
        if hit(c, Key::Tab) && !self.tabs.is_empty() { self.cur = (self.cur + 1) % self.tabs.len(); }
        if hit(none, Key::F11) { self.toggle_full(); }
        if self.tabs.is_empty() { return; }
        let i = self.cur;
        let id = self.tabs[i].id;
        let mut t = self.tabs.remove(i);
        if hit(cs, Key::S) { view::commit(self, &mut t); let _ = self.tx.send(Box::new(move |a| a.save(id, true, false))); }
        if hit(c, Key::S) { view::commit(self, &mut t); let _ = self.tx.send(Box::new(move |a| a.save(id, false, false))); }
        if hit(c, Key::P) { let h = hwnd(frame); view::commit(self, &mut t); self.print(&t, h); }
        if hit(c, Key::F) { self.set.side = Some(3); self.focus_search = true; }
        if hit(c, Key::G) { self.dlg = Some(Dlg::Goto(String::new())); }
        if hit(c, Key::W) { let _ = self.tx.send(Box::new(move |a| a.ask_close(id))); }
        if hit(none, Key::F3) { self.next_hit(&mut t, false); }
        if hit(Modifiers::SHIFT, Key::F3) { self.next_hit(&mut t, true); }
        for k in [Key::Plus, Key::Equals] { if hit(c, k) { let z = t.zoom * 1.2; view::zoom_to(&mut t, z, None); } }
        if hit(c, Key::Minus) { let z = t.zoom / 1.2; view::zoom_to(&mut t, z, None); }
        if hit(c, Key::Num0) { view::zoom_to(&mut t, 1., None); }
        if hit(c, Key::Num1) { t.fit = Fit::Width; }
        if hit(c, Key::Num2) { t.fit = Fit::Page; }
        if !typing && t.editing.is_none() {
            if hit(cs, Key::Z) || hit(c, Key::Y) { self.step(id, false); }
            if hit(c, Key::Z) { self.step(id, true); }
            if t.mode == Mode::Pages && hit(c, Key::A) { t.pages = (0..t.n()).collect(); }
            if hit(c, Key::A) { let p = t.page; if let Some(d) = t.page_data(p) { t.sel = Some(Sel { a: (p, 0), b: (p, d.chars.len()) }); } }
            if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) && t.sel.is_some() { if t.info.can(PERM_COPY) { ctx.copy_text(t.selected_text()); } else { self.toast("The author doesn't allow copying from this document.".into()); } }
            if hit(none, Key::Delete) { if t.mode == Mode::Pages && !t.pages.is_empty() { let v: Vec<usize> = t.pages.iter().copied().collect(); self.edit(id, "Delete pages", None, move |d| d.delete_pages(&v)); } else { view::delete_picked(self, &mut t); } }
            if hit(none, Key::Enter) { if let Some(Picked::Item(p, x)) = t.picked.clone() { view::edit_block(&mut t, p, &x); } }
            if hit(none, Key::Escape) { if self.full { self.toggle_full(); } else if t.picked.is_some() || t.sel.is_some() { t.picked = None; t.sel = None; } else { t.tool = if t.mode == Mode::Edit { Tool::Object } else { Tool::Select }; } }
            let (page, step) = (t.view.height() - 40., 60.);
            for (k, d) in [(Key::PageDown, page), (Key::Space, page), (Key::PageUp, -page), (Key::ArrowDown, step), (Key::ArrowUp, -step)] {
                if hit(none, k) { if t.flow == Flow::Single && matches!(k, Key::PageDown | Key::PageUp | Key::Space) { let p = if d > 0. { t.page + 1 } else { t.page.saturating_sub(1) }; t.jump = Some((p.min(t.n() - 1), None)); } else { t.scroll.y += d; } }
            }
            if hit(none, Key::ArrowRight) { let p = (t.page + if t.flow == Flow::Two { 2 } else { 1 }).min(t.n() - 1); t.jump = Some((p, None)); }
            if hit(none, Key::ArrowLeft) { let p = t.page.saturating_sub(if t.flow == Flow::Two { 2 } else { 1 }); t.jump = Some((p, None)); }
            if hit(none, Key::Home) { t.go(0, None); }
            if hit(none, Key::End) { let n = t.n(); t.go(n, None); }
            if hit(Modifiers::ALT, Key::ArrowLeft) { if let Some((p, s)) = t.back.pop() { t.page = p; t.scroll = s; } }
        }
        self.tabs.insert(i.min(self.tabs.len()), t);
    }
    pub fn toggle_full(&mut self) { self.full = !self.full; self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.full)); if self.full { let i = self.cur; if let Some(t) = self.tabs.get_mut(i) { t.fit = Fit::Page; } } }
    pub fn open_dialog(&mut self) { self.pick("Open", &[("PDFs and images", PDF_IMG)], true, |app, v| for p in v { app.open(p); }); }

    fn tab_bar(&mut self, ui: &mut Ui) {
        let p = theme::pal(ui.ctx());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            let m = tool(ui, icons::MENU, "File", false, true, "File menu");
            Popup::menu(&m).show(|ui| self.file_menu(ui));
            theme::vline(ui);
            let (mut go, mut shut) = (None, None);
            let room = ((ui.available_width() - 90.) / self.tabs.len().max(1) as f32).clamp(70., 210.);
            for (i, t) in self.tabs.iter().enumerate() {
                let on = i == self.cur;
                let (r, resp) = ui.allocate_exact_size(vec2(room, 32.), Sense::click());
                resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, t.title()));
                let resp = resp.on_hover_text(t.path.as_ref().map(|p| p.display().to_string()).unwrap_or("Not saved yet".into()));
                ui.painter().rect_filled(r, CornerRadius { nw: 7, ne: 7, sw: 0, se: 0 }, if on { p.strip } else if resp.hovered() { p.hover } else { Color32::TRANSPARENT });
                let x = Rect::from_center_size(pos2(r.right() - 15., r.center().y), vec2(20., 20.));
                let xr = ui.interact(x, resp.id.with("x"), Sense::click()).on_hover_text("Close (Ctrl+W)");
                if xr.hovered() { ui.painter().rect_filled(x, 4., p.soft); }
                if on || resp.hovered() || xr.hovered() { ui.painter().text(x.center(), Align2::CENTER_CENTER, icons::X, FontId::new(13., FontFamily::Name("icons".into())), p.dim); }
                let g = ui.painter().layout(t.title(), FontId::proportional(13.), if on { p.text } else { p.dim }, f32::INFINITY);
                ui.painter().with_clip_rect(r.with_max_x(r.right() - 27.)).galley_with_override_text_color(pos2(r.left() + 11., r.center().y - g.size().y / 2.), g, if on { p.text } else { p.dim });
                if resp.clicked() { go = Some(i); }
                if xr.clicked() || resp.middle_clicked() { shut = Some(t.id); }
            }
            if let Some(i) = go { self.cur = i; }
            if let Some(id) = shut { self.ask_close(id); }
            if tool(ui, icons::PLUS, "", false, true, "Open a file (Ctrl+O)").clicked() { self.open_dialog(); }
            if self.opening > 0 { ui.add(Spinner::new().size(16.)); }
        });
    }
    fn file_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(230.);
        let id = self.tabs.get(self.cur).map(|t| t.id);
        let on = id.is_some();
        let item = |ui: &mut Ui, on: bool, s: &str, k: &str| ui.add_enabled(on, Button::new(s).shortcut_text(theme::keys(k).into_owned()).frame_when_inactive(false)).clicked();
        if item(ui, true, "Open…", "Ctrl+O") { self.open_dialog(); }
        if item(ui, true, "New blank PDF", "") { self.build("Untitled.pdf".into(), |_| Doc::blank((595., 842.))); }
        if item(ui, true, "Combine files…", "") { self.combine(); }
        if item(ui, true, "Images to PDF…", "") { self.pick("Choose images", &[("Images", IMG)], true, |app, v| if !v.is_empty() { app.images_to_pdf(v) }); }
        ui.separator();
        if item(ui, on, "Save", "Ctrl+S") { self.save(id.unwrap(), false, false); }
        if item(ui, on, "Save as…", "Ctrl+Shift+S") { self.save(id.unwrap(), true, false); }
        if item(ui, on, "Properties…", "") { self.open_props(id.unwrap()); }
        if item(ui, on, "Close", "Ctrl+W") { self.ask_close(id.unwrap()); }
        ui.separator();
        if item(ui, true, "Make Quire the default PDF app…", "") { self.make_default(); }
        if item(ui, true, "Keyboard shortcuts", "") { self.dlg = Some(Dlg::Keys); }
        if item(ui, true, "About Quire", "") { self.dlg = Some(Dlg::About); }
    }
    pub fn make_default(&mut self) {
        #[cfg(target_os = "macos")]
        return if !shell::is_registered() { self.fail("Move Quire to Applications first", "Drag Quire PDF into your Applications folder, open it from there, then try again.".into()) }
            else if shell::make_default() { self.is_default = true; self.toast("Done. PDFs now open in Quire.".into()) }
            else { self.fail("macOS didn't allow the change", "In Finder, click a PDF, choose File › Get Info, pick Quire PDF under “Open with”, then click Change All.".into()) };
        #[cfg(windows)]
        if shell::is_registered() { shell::open_default_settings(); self.dlg = Some(Dlg::Error("Make Quire your default".into(), "Windows Settings has opened on Quire's page. Click “Set default” at the top, or click .pdf and choose Quire PDF.\n\nWindows only lets you make this choice yourself, so no app can do it for you.".into())); }
        else { self.fail("Install Quire first", "Run the Quire installer once so Windows knows the app, then come back here.".into()); }
    }
    pub fn open_props(&mut self, id: u64) {
        self.job(move |e| { let d = e.doc(id)?; Ok((["Title", "Author", "Subject", "Keywords"].map(|k| d.meta(k)), ["Creator", "Producer", "CreationDate", "ModDate"].map(|k| d.meta(k)))) }, move |app, r: Res<([String; 4], [String; 4])>| if let Ok((v, fixed)) = r { app.dlg = Some(Dlg::Props { id, old: v.clone(), v, fixed }); });
    }

    fn mode_bar(&mut self, ui: &mut Ui, t: &mut Tab, frame: &eframe::Frame) {
        let p = theme::pal(ui.ctx());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            for (m, n) in [(Mode::Read, "Read"), (Mode::Comment, "Comment"), (Mode::Edit, "Edit"), (Mode::Pages, "Pages"), (Mode::Forms, "Forms"), (Mode::Sign, "Sign"), (Mode::Protect, "Protect"), (Mode::Tools, "Tools")] {
                let on = t.mode == m;
                let g = ui.painter().layout_no_wrap(n.into(), FontId::new(13.5, if on { FontFamily::Name("bold".into()) } else { FontFamily::Proportional }), p.text);
                let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 22., 32.), Sense::click());
                resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, n));
                if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(r.shrink2(vec2(1., 3.)), 6., p.hover); }
                ui.painter().galley_with_override_text_color(r.center() - g.size() / 2., g, if on { p.accent } else { p.text });
                if on { ui.painter().rect_filled(Rect::from_min_max(pos2(r.left() + 10., r.bottom() - 2.5), pos2(r.right() - 10., r.bottom())), 1., p.accent); }
                if resp.clicked() { view::commit(self, t); t.mode = m; t.picked = None; t.pages.clear(); t.tool = if m == Mode::Edit { Tool::Object } else { Tool::Select }; }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                let id = t.id;
                if tool(ui, if self.set.dark { icons::SUN } else { icons::MOON }, "", false, true, if self.set.dark { "Light app theme" } else { "Dark app theme" }).clicked() { self.set.dark = !self.set.dark; }
                if tool(ui, icons::SEARCH, "", self.set.side == Some(3), true, "Search (Ctrl+F)").clicked() { self.set.side = Some(3); self.focus_search = true; }
                if tool(ui, icons::PRINTER, "", false, true, "Print (Ctrl+P)").clicked() { let h = hwnd(frame); view::commit(self, t); self.print(t, h); }
                if tool(ui, icons::SAVE, "", false, t.info.modified || t.path.is_none(), "Save (Ctrl+S)").clicked() { view::commit(self, t); let _ = self.tx.send(Box::new(move |a| a.save(id, false, false))); }
                theme::vline(ui);
                let tip = |w: &str, s: &Option<String>, k: &str| s.as_ref().map(|s| format!("{w} {} ({k})", s.to_lowercase())).unwrap_or(format!("{w} ({k})"));
                if tool(ui, icons::REDO_2, "", false, t.info.redo.is_some(), &tip("Redo", &t.info.redo, "Ctrl+Y")).clicked() { self.step(id, false); }
                if tool(ui, icons::UNDO_2, "", false, t.info.undo.is_some(), &tip("Undo", &t.info.undo, "Ctrl+Z")).clicked() { self.step(id, true); }
                if let Some(b) = &t.busy { theme::vline(ui); ui.label(b); ui.add(Spinner::new().size(15.)); }
            });
        });
    }
    fn strip(&mut self, ui: &mut Ui, t: &mut Tab) {
        let wide = ui.available_width() > 1080.;
        let lab = |s: &'static str| if wide { s } else { "" };
        let id = t.id;
        ScrollArea::horizontal().scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| ui.horizontal(|ui| {
            ui.set_min_height(32.); // the red button is taller; keep the bar still
            ui.spacing_mut().item_spacing.x = 2.;
            let pick = |ui: &mut Ui, t: &mut Tab, k: Tool, ico, label: &str, tip| if tool(ui, ico, label, t.tool == k, true, tip).clicked() { t.picked = None; t.tool = k; };
            match t.mode {
                Mode::Read => {
                    pick(ui, t, Tool::Select, icons::MOUSE_POINTER_2, "Select", "Select text and comments");
                    pick(ui, t, Tool::Hand, icons::HAND, "Pan", "Drag to move the page");
                    theme::vline(ui);
                    for (f, i, n) in [(Fit::Width, icons::MOVE_HORIZONTAL, "Fit width"), (Fit::Page, icons::MAXIMIZE, "Fit page")] { if tool(ui, i, n, t.fit == f, true, n).clicked() { t.fit = f; } }
                    theme::vline(ui);
                    for (f, i, n) in [(Flow::Scroll, icons::ROWS_2, "Continuous"), (Flow::Single, icons::FILE, "Single page"), (Flow::Two, icons::COLUMNS_2, "Two pages")] { if tool(ui, i, lab(n), t.flow == f, true, n).clicked() { let p = t.page; t.flow = f; self.set.flow = f; t.jump = Some((p, None)); } }
                    theme::vline(ui);
                    if tool(ui, icons::ROTATE_CW, "", t.turn != 0, true, "Turn the view (doesn't change the file)").clicked() { t.turn = (t.turn + 1) % 4; }
                    if tool(ui, icons::MOON, lab("Night pages"), self.set.night, true, "Dark pages for reading at night").clicked() { self.set.night = !self.set.night; }
                    if tool(ui, icons::EXPAND, lab("Full screen"), false, true, "Full screen (F11)").clicked() { self.toggle_full(); }
                }
                Mode::Comment => {
                    pick(ui, t, Tool::Select, icons::MOUSE_POINTER_2, "", "Select");
                    theme::vline(ui);
                    pick(ui, t, Tool::Highlight, icons::HIGHLIGHTER, "Highlight", "Drag over text to highlight it");
                    pick(ui, t, Tool::Underline, icons::UNDERLINE, "", "Underline text");
                    pick(ui, t, Tool::Strike, icons::STRIKETHROUGH, "", "Strike through text");
                    pick(ui, t, Tool::Squiggly, icons::SPLINE, "", "Squiggly underline");
                    theme::vline(ui);
                    pick(ui, t, Tool::Note, icons::STICKY_NOTE, "Note", "Click to add a note");
                    pick(ui, t, Tool::TextBox, icons::TYPE, "Text box", "Click or drag to type on the page");
                    theme::vline(ui);
                    pick(ui, t, Tool::Pen, icons::PEN_LINE, "Draw", "Draw freehand");
                    pick(ui, t, Tool::Eraser, icons::ERASER, "", "Erase drawings");
                    pick(ui, t, Tool::Rect, icons::SQUARE, "", "Rectangle (Shift for a square)");
                    pick(ui, t, Tool::Oval, icons::CIRCLE, "", "Oval (Shift for a circle)");
                    pick(ui, t, Tool::Line, icons::MINUS, "", "Line");
                    pick(ui, t, Tool::Arrow, icons::ARROW_UP_RIGHT, "", "Arrow");
                    let m = tool(ui, icons::STAMP, "Stamp", matches!(t.tool, Tool::Stamp(_)), true, "Rubber stamps");
                    Popup::menu(&m).show(|ui| for s in ["APPROVED", "REJECTED", "DRAFT", "FINAL", "CONFIDENTIAL", "FOR REVIEW", "PAID", "VOID", "COPY"] { if ui.button(s).clicked() { t.picked = None; t.tool = Tool::Stamp(s.into()); } });
                    theme::vline(ui);
                    self.colours(ui, t);
                }
                Mode::Edit => {
                    pick(ui, t, Tool::Object, icons::MOUSE_POINTER_2, "Edit content", "Click text or images to change them");
                    pick(ui, t, Tool::AddText, icons::TYPE, "Add text", "Click or drag to add text");
                    if tool(ui, icons::IMAGE_PLUS, "Add image", t.tool == Tool::AddImage, true, "Add a picture").clicked() { self.choose_picture(id); }
                    pick(ui, t, Tool::Link, icons::LINK, "Link", "Drag to add a web link");
                    pick(ui, t, Tool::Crop, icons::CROP, "Crop", "Drag the area to keep");
                    theme::vline(ui);
                    self.type_controls(ui, t);
                }
                Mode::Pages => {
                    let sel: Vec<usize> = if t.pages.is_empty() { vec![t.page] } else { t.pages.iter().copied().collect() };
                    let at = sel.last().unwrap() + 1;
                    let m = tool(ui, icons::FILE_PLUS, "Insert", false, true, "Insert pages after the selection");
                    let sz = t.info.sizes[at - 1];
                    Popup::menu(&m).show(|ui| {
                        if ui.button("Blank page").clicked() { self.edit(id, "Insert page", None, move |d| d.insert_blank(at, sz)); }
                        if ui.button("Pages from a file…").clicked() { self.pick("Insert pages from", &[("PDFs and images", PDF_IMG)], true, move |app, v| if !v.is_empty() { app.edit(id, "Insert pages", None, move |d| { let mut at = at; for p in &v { let s = load_any(p)?; let n = s.count(); d.insert_from(at, &s, &(0..n).collect::<Vec<_>>())?; at += n; } Ok(()) }); }); }
                    });
                    let n = sel.len();
                    if tool(ui, icons::FILE_OUTPUT, "Extract", false, true, "Save pages as a new PDF").clicked() { self.dlg = Some(Dlg::Extract { id, range: compact(&sel), split: false }); }
                    if tool(ui, icons::SCISSORS, "Split", false, t.n() > 1, "Split into several files").clicked() { self.dlg = Some(Dlg::Split { id, every: 1 }); }
                    if tool(ui, icons::COPY, "Duplicate", false, true, "Duplicate the selected pages").clicked() { let s = sel.clone(); self.edit(id, "Duplicate pages", None, move |d| d.duplicate(&s)); }
                    theme::vline(ui);
                    for (i, k, tip) in [(icons::ROTATE_CCW, -1, "Rotate left"), (icons::ROTATE_CW, 1, "Rotate right")] { if tool(ui, i, "", false, true, tip).clicked() { let s = sel.clone(); self.edit(id, "Rotate pages", None, move |d| d.rotate_pages(&s, k)); } }
                    if tool(ui, icons::TRASH_2, "Delete", false, n < t.n(), "Delete the selected pages (Del)").clicked() { let s = sel.clone(); t.pages.clear(); self.edit(id, "Delete pages", None, move |d| d.delete_pages(&s)); }
                    theme::vline(ui);
                    if tool(ui, icons::SQUARE_CHECK, "Select all", false, true, "Select every page (Ctrl+A)").clicked() { t.pages = (0..t.n()).collect(); }
                    if !t.pages.is_empty() { theme::dim(ui, format!("{} of {} selected. Drag to reorder.", t.pages.len(), t.n())); } else { theme::dim(ui, "Click pages to select, drag to reorder"); }
                }
                Mode::Forms => {
                    pick(ui, t, Tool::Select, icons::TEXT_CURSOR_INPUT, "Fill in", "Click a field and type");
                    theme::vline(ui);
                    pick(ui, t, Tool::Field(0), icons::TYPE, "Text field", "Drag where the field should go");
                    pick(ui, t, Tool::Field(1), icons::FILE_TEXT, "Paragraph field", "A field with several lines");
                    pick(ui, t, Tool::Field(2), icons::SQUARE_CHECK, "Checkbox", "Click to add a checkbox");
                    pick(ui, t, Tool::Field(3), icons::LIST, "Dropdown", "A list of choices");
                    theme::vline(ui);
                    if tool(ui, icons::LAYERS, "Flatten", false, true, "Turn fields and comments into permanent page content").clicked() { self.ask_flatten(id); }
                }
                Mode::Sign => {
                    let mut gone = None;
                    for (n, s) in self.set.sigs.clone().iter().enumerate() {
                        let name = match s { Sig::Typed(x) => x.clone(), Sig::Ink(..) => format!("Signature {}", n + 1), Sig::Image(_) => format!("Image {}", n + 1) };
                        let r = tool(ui, icons::SIGNATURE, &name, t.tool == Tool::Sign(n), true, "Click, then click the page to place it. Right-click to remove.");
                        if r.clicked() { t.picked = None; t.tool = Tool::Sign(n); }
                        r.context_menu(|ui| if ui.button("Remove this signature").clicked() { gone = Some(n); });
                    }
                    if let Some(n) = gone { self.set.sigs.remove(n); t.tool = Tool::Select; }
                    if tool(ui, icons::PLUS, "New signature", false, true, "Draw, type or import a signature").clicked() { self.dlg = Some(Dlg::sign()); }
                    if matches!(t.tool, Tool::Sign(_)) { theme::dim(ui, "Click the page to place it, then drag to move or resize"); }
                    if t.info.signatures > 0 { theme::vline(ui); ui.label(format!("This document has {} digital signature{}", t.info.signatures, if t.info.signatures == 1 { "" } else { "s" })); }
                }
                Mode::Protect => {
                    if tool(ui, icons::LOCK, if t.info.encrypted { "Change password" } else { "Set password" }, false, true, "Encrypt with a password (AES-256)").clicked() { self.dlg = Some(Dlg::Protect { id, open: String::new(), again: String::new(), owner: String::new(), print: true, copy: true, modify: true }); }
                    if tool(ui, icons::LOCK_OPEN, "Remove password", false, t.info.encrypted, "Save without a password").clicked() { self.edit(id, "Remove password", None, |d| d.unprotect()); }
                    theme::vline(ui);
                    pick(ui, t, Tool::Redact, icons::EYE_OFF, "Mark for redaction", "Drag over anything that must be removed. Click a mark to clear it.");
                    let any: usize = t.find.hits.values().map(Vec::len).sum();
                    if any > 0 && tool(ui, icons::SEARCH, &format!("Mark {any} search results"), false, true, "Mark every search match").clicked() { self.mark_hits(t); }
                    let n = t.marks.len();
                    if n > 0 && theme::danger(ui, &format!("Apply {n} redaction{}", if n == 1 { "" } else { "s" })).clicked() {
                        let marks = t.marks.clone();
                        self.dlg = Some(Dlg::confirm("Permanently remove marked content?", "The text and images under the marks are deleted from the file, not just covered. You can undo this until you close the document. Work on a copy if you need the original.", "Remove content", move |app| app.redact(id, marks)));
                    }
                    theme::vline(ui);
                    if tool(ui, icons::BRUSH_CLEANING, "Remove hidden data", false, true, "Remove author, history and other metadata").clicked() { self.edit_then(id, "Remove hidden data", None, |d| d.strip_hidden(), |a| a.toast("Hidden data removed.".into())); }
                }
                Mode::Tools => {
                    if tool(ui, icons::COMBINE, "Combine", false, true, "Combine files into one PDF").clicked() { self.combine(); }
                    if tool(ui, icons::MINIMIZE_2, "Reduce size", false, true, "Make the file smaller").clicked() { self.dlg = Some(Dlg::Shrink { id, how: crate::structure::Squeeze::Balanced }); }
                    if tool(ui, icons::SCAN_TEXT, "Recognize text", false, true, "Make scans searchable (OCR)").clicked() { self.dlg = Some(Dlg::Ocr { id, langs: crate::ocr::languages(), lang: 0, all: false }); }
                    theme::vline(ui);
                    if tool(ui, icons::DROPLETS, "Watermark", false, true, "Text across every page").clicked() { self.dlg = Some(Dlg::Watermark { id, text: "CONFIDENTIAL".into(), range: "all".into(), size: 64., angle: 45., alpha: 25., color: [190, 30, 45, 255], behind: false }); }
                    if tool(ui, icons::HASH, "Header & footer", false, true, "Page numbers, dates, Bates numbers").clicked() { self.dlg = Some(Dlg::Header { id, s: ["", "", "", "", "Page {page} of {pages}", ""].map(String::from), range: "all".into(), size: 10., start: 1 }); }
                    theme::vline(ui);
                    let m = tool(ui, icons::DOWNLOAD, "Export", false, t.info.can(PERM_COPY), "Save as another format");
                    Popup::menu(&m).show(|ui| {
                        if ui.button("Word document (.docx)").clicked() { self.export_word(t); }
                        if ui.button("Images…").clicked() { self.dlg = Some(Dlg::Images { id, range: "all".into(), dpi: 150., jpg: false }); }
                        if ui.button("Plain text (.txt)").clicked() { self.export_text(t); }
                    });
                    if tool(ui, icons::LAYERS, "Flatten", false, true, "Turn fields and comments into permanent page content").clicked() { self.ask_flatten(id); }
                    if tool(ui, icons::INFO, "Properties", false, true, "Title, author and file details").clicked() { self.open_props(id); }
                }
            }
        }));
    }
    fn ask_flatten(&mut self, id: u64) { self.dlg = Some(Dlg::confirm("Flatten this document?", "Comments and form fields become part of the page and can no longer be edited.", "Flatten", move |app| app.edit(id, "Flatten", None, |d| d.flatten()))); }
    fn mark_hits(&mut self, t: &mut Tab) {
        let (id, h): (u64, Vec<(usize, usize, usize)>) = (t.id, t.find.hits.iter().flat_map(|(p, h)| h.iter().map(move |h| (*p, h.at, h.len))).collect());
        self.job(move |e| { let d = e.doc(id)?; let mut v = vec![]; let mut last: Option<(usize, PageData)> = None; for (p, a, n) in h { if last.as_ref().is_none_or(|l| l.0 != p) { last = Some((p, d.page_data(p)?)); } v.extend(line_rects(&last.as_ref().unwrap().1, a, a + n).into_iter().map(|r| (p, r))); } Ok(v) },
            move |app, r: Res<Vec<(usize, R)>>| if let (Ok(v), Some(t)) = (r, app.tab(id)) { for m in v { if !t.marks.contains(&m) { t.marks.push(m); } } });
    }
    fn redact(&mut self, id: u64, marks: Vec<(usize, R)>) {
        let flat = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let f2 = flat.clone();
        if let Some(t) = self.tab(id) { t.busy = Some("Removing content".into()); t.marks.clear(); }
        self.edit_then(id, "Redact", None, move |d| {
            let mut by: std::collections::BTreeMap<usize, Vec<R>> = Default::default();
            for (p, r) in marks { by.entry(p).or_default().push(r); }
            for (p, r) in by { if d.redact(p, &r)? { f2.fetch_add(1, std::sync::atomic::Ordering::Relaxed); } }
            d.scrub_removed()
        }, move |app| { let n = flat.load(std::sync::atomic::Ordering::Relaxed); app.toast(if n == 0 { "Content removed. Save to make it permanent.".into() } else { format!("Content removed. {n} page{} became an image because some content couldn't be cut precisely.", if n == 1 { "" } else { "s" }) }); });
    }
    fn export_word(&mut self, t: &mut Tab) {
        let (id, stem) = (t.id, stem(&t.name));
        self.pick_save(stem + ".docx", "docx", None, move |app, p| {
            if let Some(t) = app.tab(id) { t.busy = Some("Exporting to Word".into()); }
            app.job(move |e| e.doc(id).and_then(|d| d.docx(|_, _| {})).and_then(|b| write_safely(&p, &b)).map(|_| p), move |app, r| { if let Some(t) = app.tab(id) { t.busy = None; } match r { Ok(p) => app.toast_file(format!("Exported {}", file_name(&p)), p), Err(e) => app.fail("Couldn't export", e) } });
        });
    }
    fn export_text(&mut self, t: &Tab) {
        let (id, stem) = (t.id, stem(&t.name));
        self.pick_save(stem + ".txt", "txt", None, move |app, p| app.job(move |e| { let d = e.doc(id)?; let mut s = String::new(); for i in 0..d.count() { s += &d.text(i)?; s += "\n\n"; } write_safely(&p, s.replace('\n', "\r\n").as_bytes())?; Ok(p) }, |app, r: Res<PathBuf>| match r { Ok(p) => app.toast_file(format!("Exported {}", file_name(&p)), p), Err(e) => app.fail("Couldn't export", e) }));
    }
    /// Colour, thickness and fill. Changes apply to the picked comment, or to the next one drawn.
    fn colours(&mut self, ui: &mut Ui, t: &mut Tab) {
        const SW: [([u8; 4], &str); 7] = [([255, 209, 71, 255], "Yellow"), ([140, 214, 120, 255], "Green"), ([120, 190, 255, 255], "Light blue"), ([214, 48, 49, 255], "Red"), ([28, 90, 200, 255], "Blue"), ([120, 60, 180, 255], "Purple"), ([20, 20, 20, 255], "Black")];
        let picked = match &t.picked { Some(Picked::Annot(p, a)) if a.kind != AK::Other && !(a.kind == AK::Stamp) => Some((*p, a.clone())), _ => None };
        let hi = picked.as_ref().map_or(matches!(t.tool, Tool::Highlight | Tool::Note), |a| matches!(a.1.kind, AK::Highlight | AK::Note));
        let is_text = picked.as_ref().map_or(t.tool == Tool::TextBox, |a| a.1.kind == AK::Text) || t.editing.is_some();
        if is_text { self.type_controls(ui, t); return; }
        let now = picked.as_ref().map(|a| a.1.color).unwrap_or(if hi { self.set.hilite } else { self.set.ink });
        let mut new = None;
        for (c, n) in SW { if theme::swatch(ui, c, c[..3] == now[..3], n).clicked() { new = Some(c); } }
        let mut c = Color32::from_rgb(now[0], now[1], now[2]);
        if ui.color_edit_button_srgba(&mut c).on_hover_text("Any colour").changed() { new = Some([c.r(), c.g(), c.b(), 255]); }
        let mut w = picked.as_ref().map(|a| a.1.width).unwrap_or(self.set.width);
        let shape = picked.as_ref().map_or(matches!(t.tool, Tool::Pen | Tool::Rect | Tool::Oval | Tool::Line | Tool::Arrow), |a| matches!(a.1.kind, AK::Ink | AK::Rect | AK::Oval));
        let mut restroke = false;
        if shape {
            let r = ui.add(DragValue::new(&mut w).range(0.25..=24.).speed(0.1).suffix(" pt")).on_hover_text("Line thickness");
            restroke = r.drag_stopped() || r.lost_focus();
            if r.changed() { self.set.width = w; }
        }
        let boxy = picked.as_ref().map_or(matches!(t.tool, Tool::Rect | Tool::Oval), |a| matches!(a.1.kind, AK::Rect | AK::Oval));
        let mut fill = picked.as_ref().map(|a| a.1.fill).unwrap_or(self.set.fill);
        let mut refill = false;
        if boxy {
            let mut on = fill.is_some();
            if ui.checkbox(&mut on, "Fill").changed() { fill = on.then_some([255, 244, 200, 255]); refill = true; }
            if let Some(f) = &mut fill { let mut c = Color32::from_rgb(f[0], f[1], f[2]); if ui.color_edit_button_srgba(&mut c).changed() { *f = [c.r(), c.g(), c.b(), 255]; refill = true; } }
            if refill { self.set.fill = fill; }
        }
        if let Some(c) = new { if hi { self.set.hilite = c } else { self.set.ink = c } }
        if let Some((p, a)) = picked { if new.is_some() || refill || restroke && (w - a.width).abs() > 0.01 {
            let mut s = Spec::of(&a);
            if let Some(c) = new { s.color = c; }
            s.fill = fill; s.width = w;
            t.repick = Some((p, a.r));
            self.edit(t.id, "Change comment", Some(p), move |d| d.redo_annot(p, a.idx, &s));
        } }
    }
    /// Font controls for the text being edited, or for the next text added.
    fn type_controls(&mut self, ui: &mut Ui, t: &mut Tab) {
        let live = t.editing.as_ref().filter(|e| matches!(e.kind, EditKind::NewText | EditKind::NewBox | EditKind::Block { .. } | EditKind::BoxText(_)));
        let mut s: Style = live.map(|e| e.style.clone()).unwrap_or(self.set.text.clone().into());
        let before = s.clone();
        ComboBox::from_id_salt("family").width(150.).selected_text(s.family.clone()).height(340.).show_ui(ui, |ui| {
            for f in ["Arial", "Calibri", "Times New Roman", "Georgia", "Courier New", "Segoe UI"] { ui.selectable_value(&mut s.family, f.into(), f); }
            ui.separator();
            for f in FAMILIES.iter() { ui.selectable_value(&mut s.family, f.clone(), f); }
        });
        ui.add(DragValue::new(&mut s.size).range(2.0..=400.).speed(0.25).max_decimals(1).suffix(" pt")).on_hover_text("Text size");
        if tool(ui, icons::BOLD, "", s.bold, true, "Bold").clicked() { s.bold = !s.bold; }
        if tool(ui, icons::ITALIC, "", s.italic, true, "Italic").clicked() { s.italic = !s.italic; }
        let mut c = Color32::from_rgb(s.color[0], s.color[1], s.color[2]);
        if ui.color_edit_button_srgba(&mut c).on_hover_text("Text colour").changed() { s.color = [c.r(), c.g(), c.b(), 255]; }
        if s != before {
            if let Some(e) = t.editing.as_mut() { e.style = s.clone(); if matches!(e.kind, EditKind::Block { .. }) { return; } }
            self.set.text = crate::settings::TextSet { family: s.family, bold: s.bold, italic: s.italic, size: s.size, color: s.color };
        }
    }
    fn status(&mut self, ui: &mut Ui, t: &mut Tab) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            if tool(ui, icons::CHEVRON_LEFT, "", false, t.page > 0, "Previous page").clicked() { let p = t.page.saturating_sub(1); t.jump = Some((p, None)); }
            let mut p = t.page + 1;
            if ui.add(DragValue::new(&mut p).range(1..=t.n()).speed(0.1)).on_hover_text("Go to page (Ctrl+G)").changed() { t.jump = Some((p - 1, None)); }
            theme::dim(ui, format!("of {}", t.n()));
            if tool(ui, icons::CHEVRON_RIGHT, "", false, t.page + 1 < t.n(), "Next page").clicked() { let p = t.page + 1; t.jump = Some((p, None)); }
            if t.info.encrypted { theme::vline(ui); ui.label(theme::icon(icons::LOCK, 13.)).on_hover_text("Password-protected"); }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, icons::ZOOM_IN, "", false, true, "Zoom in (Ctrl +)").clicked() { let z = t.zoom * 1.2; view::zoom_to(t, z, None); }
                let mut z = t.zoom * 100.;
                if ui.add(DragValue::new(&mut z).range(8.0..=6400.).max_decimals(0).suffix("%")).changed() { view::zoom_to(t, z / 100., None); }
                if tool(ui, icons::ZOOM_OUT, "", false, true, "Zoom out (Ctrl −)").clicked() { let z = t.zoom / 1.2; view::zoom_to(t, z, None); }
                let s = t.info.sizes[t.page];
                theme::dim(ui, format!("{:.0} × {:.0} mm", s.0 * 0.352778, s.1 * 0.352778));
            });
        });
    }
}

/// Debug builds only: replay input from a file, so the real window can be tested without a mouse.
#[cfg(debug_assertions)]
fn scripted(ctx: &Context, raw: &mut RawInput) {
    use std::sync::Mutex;
    static Q: Mutex<Vec<String>> = Mutex::new(vec![]);
    static AT: Mutex<Pos2> = Mutex::new(Pos2::ZERO);
    let Some(f) = std::env::var_os("QUIRE_SCRIPT") else { return };
    ctx.request_repaint();
    let mut q = Q.lock().unwrap();
    if q.is_empty() { if let Ok(s) = std::fs::read_to_string(&f) {
        let _ = std::fs::remove_file(&f);
        for c in s.split(';').map(str::trim).filter(|c| !c.is_empty()) {
            let a: Vec<&str> = c.split(' ').collect();
            let n = |i: usize| a[i].parse::<f32>().unwrap();
            match a[0] {
                "click" | "right" => { let b = if a[0] == "click" { 1 } else { 2 }; q.extend([format!("m {} {}", a[1], a[2]), "n".into(), format!("d {b}"), format!("u {b}"), "n".into()]); }
                "dbl" => q.extend([format!("m {} {}", a[1], a[2]), "n".into(), "d 1".into(), "u 1".into(), "d 1".into(), "u 1".into(), "n".into()]),
                "drag" => { q.extend([format!("m {} {}", a[1], a[2]), "n".into(), "d 1".into()]); for i in 1..=10 { let k = i as f32 / 10.; q.push(format!("m {} {}", n(1) + (n(3) - n(1)) * k, n(2) + (n(4) - n(2)) * k)); } q.extend(["n".into(), "u 1".into(), "n".into()]); }
                "wait" => q.extend(std::iter::repeat_n("n".to_string(), n(1) as usize)),
                _ => q.push(c.into()),
            }
        }
        q.reverse();
    } }
    raw.events.retain(|e| !matches!(e, egui::Event::PointerGone | egui::Event::PointerMoved(_)));
    raw.focused = true;
    let Some(c) = q.pop() else { return };
    let (k, rest) = c.split_once(' ').unwrap_or((&c, ""));
    let mut at = AT.lock().unwrap();
    match k {
        "m" => { let (x, y) = rest.split_once(' ').unwrap(); *at = pos2(x.parse().unwrap(), y.parse().unwrap()); raw.events.push(egui::Event::PointerMoved(*at)); }
        "d" | "u" => raw.events.push(egui::Event::PointerButton { pos: *at, button: if rest == "2" { PointerButton::Secondary } else { PointerButton::Primary }, pressed: k == "d", modifiers: Default::default() }),
        "type" => raw.events.push(egui::Event::Text(rest.into())),
        "key" => { let v: Vec<&str> = rest.split('+').collect(); let m = Modifiers { ctrl: v.contains(&"Ctrl"), command: v.contains(&"Ctrl"), shift: v.contains(&"Shift"), ..Default::default() }; let key = Key::from_name(v.last().unwrap()).unwrap(); for pressed in [true, false] { raw.events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: m }); } }
        "shot" => { let _ = std::fs::write(format!("{rest}.ready"), ""); }
        _ => {}
    }
}

impl eframe::App for App {
    #[cfg(debug_assertions)]
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut RawInput) { scripted(ctx, raw); }
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        while let Ok(f) = self.rx.try_recv() { f(self); }
        if self.dark != Some(self.set.dark) { self.dark = Some(self.set.dark); theme::apply(&ctx, self.set.dark); }
        for f in ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect::<Vec<_>>()) { self.open(f); }
        if ctx.input(|i| i.viewport().close_requested()) && self.tabs.iter().any(|t| t.editing.is_some()) {
            // Finish what's being typed, let the engine take it in, then ask to close again.
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            let mut all = std::mem::take(&mut self.tabs);
            for t in &mut all { view::commit(self, t); }
            self.tabs = all;
            self.job(|_| (), |app, _| app.ctx.send_viewport_cmd(ViewportCommand::Close));
        } else if ctx.input(|i| i.viewport().close_requested()) {
            if let Some(t) = self.tabs.iter().find(|t| t.info.modified) { let (id, n) = (t.id, t.name.clone()); ctx.send_viewport_cmd(ViewportCommand::CancelClose); self.quit = true; self.dlg = Some(Dlg::Close { id, name: n }); }
        }
        shell::set_unsaved(self.tabs.iter().any(|t| t.info.modified || t.editing.is_some()));
        self.shortcuts(&ctx, frame);
        self.backup();
        let title = self.tabs.get(self.cur).map(|t| format!("{} - {}", t.title(), shell::APP)).unwrap_or(shell::APP.into());
        if ctx.data(|d| d.get_temp::<String>(Id::unique("title"))).as_ref() != Some(&title) { ctx.send_viewport_cmd(ViewportCommand::Title(title.clone())); ctx.data_mut(|d| d.insert_temp(Id::unique("title"), title)); }
        let p = theme::pal(&ctx);
        let bar = |c: Color32, m: Margin| Frame::NONE.fill(c).inner_margin(m);
        if !self.full { Panel::top("tabs").frame(bar(p.bar, Margin { left: 8, right: 8, top: 6, bottom: 0 })).show_separator_line(false).show(ui, |ui| self.tab_bar(ui)); }
        if self.tabs.is_empty() {
            CentralPanel::default().frame(bar(p.strip, Margin::ZERO)).show(ui, |ui| panels::home(self, ui));
        } else {
            let i = self.cur.min(self.tabs.len() - 1);
            let mut t = self.tabs.remove(i);
            if !self.full {
                Panel::top("modes").frame(bar(p.strip, Margin { left: 8, right: 8, top: 2, bottom: 0 })).show_separator_line(false).show(ui, |ui| self.mode_bar(ui, &mut t, frame));
                Panel::top("strip").frame(bar(p.strip, Margin { left: 10, right: 8, top: 5, bottom: 6 })).show(ui, |ui| self.strip(ui, &mut t));
                Panel::bottom("status").frame(bar(p.strip, Margin { left: 8, right: 8, top: 2, bottom: 2 })).show(ui, |ui| self.status(ui, &mut t));
                panels::side(self, ui, &mut t);
            }
            CentralPanel::default().frame(bar(p.canvas, Margin::ZERO)).show(ui, |ui| if t.mode == Mode::Pages && !self.full { panels::grid(self, ui, &mut t, 150., true) } else { view::show(self, ui, &mut t) });
            if self.set.night && t.tex.is_empty() { ctx.request_repaint(); }
            self.tabs.insert(i.min(self.tabs.len()), t);
        }
        crate::dialogs::show(self, &ctx);
        self.show_toasts(&ctx);
        let mut w = std::mem::take(&mut self.wants);
        w.append(&mut self.later);
        self.eng.want(w);
        let v = ctx.input(|i| (i.viewport().maximized, i.viewport().inner_rect));
        if let Some(m) = v.0 { self.set.maximized = m; if !m && !self.full { if let Some(r) = v.1.filter(|r| r.width() > 300.) { self.set.window = Some([r.width(), r.height()]); } } }
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        for t in std::mem::take(&mut self.tabs) { if let Some(p) = &t.path { self.set.visited(p, t.page); } forget_backup(t.id); }
        self.set.save();
    }
}
impl App {
    fn show_toasts(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        self.toasts.retain(|t| now - t.1 < 5. + t.0.len() as f64 * 0.03);
        if self.toasts.is_empty() { return; }
        let p = theme::pal(ctx);
        Area::new(Id::unique("toasts")).anchor(Align2::CENTER_BOTTOM, vec2(0., -54.)).order(Order::Tooltip).show(ctx, |ui| {
            for (s, _, f) in &self.toasts { Frame::NONE.fill(p.text).corner_radius(8).inner_margin(Margin::symmetric(14, 9)).show(ui, |ui| ui.horizontal(|ui| {
                ui.label(RichText::new(s).color(p.strip));
                if let Some(f) = f { if ui.add(Button::new(RichText::new("Show in folder").color(p.strip).underline()).frame(false)).clicked() { shell::show_in_folder(f); } }
            })); }
        });
        ctx.request_repaint_after_secs(0.5);
    }
}

pub const IMG: &[&str] = &["png", "jpg", "jpeg", "bmp", "webp", "tif", "tiff", "gif"];
pub const PDF_IMG: &[&str] = &["pdf", "png", "jpg", "jpeg", "bmp", "webp", "tif", "tiff", "gif"];
const SCRIPT: &str = "Segoe Script";
static FAMILIES: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(crate::fonts::families);
fn is_image(p: &Path) -> bool { p.extension().is_some_and(|e| IMG.contains(&e.to_string_lossy().to_lowercase().as_str())) }
pub fn load_any(p: &Path) -> Res<Doc> {
    let b = std::fs::read(p).map_err(|e| format!("{}: {e}", file_name(p)))?;
    if is_image(p) { return Doc::from_images(&[Picture::read(&b)?]); }
    let mut d = Doc::open(b, "").map_err(|e| match e { OpenErr::Password => format!("{} needs a password. Open it and remove the password first.", file_name(p)), OpenErr::Other(e) => format!("{}: {e}", file_name(p)) })?;
    if d.encrypted() { d.unprotect()?; }
    Ok(d)
}
pub fn file_name(p: &Path) -> String { p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() }
pub fn stem(s: &str) -> String { s.strip_suffix(".pdf").or(s.strip_suffix(".PDF")).unwrap_or(s).to_string() }
/// "1-3, 5" for a set of zero-based pages.
pub fn compact(v: &[usize]) -> String {
    let mut out: Vec<(usize, usize)> = vec![];
    for &p in v { match out.last_mut() { Some(l) if l.1 + 1 == p => l.1 = p, _ => out.push((p, p)) } }
    out.iter().map(|(a, b)| if a == b { format!("{}", a + 1) } else { format!("{}-{}", a + 1, b + 1) }).collect::<Vec<_>>().join(", ")
}
#[cfg(not(windows))]
fn hwnd(_: &eframe::Frame) -> isize { 0 }
#[cfg(windows)]
fn hwnd(f: &eframe::Frame) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match f.window_handle().map(|h| h.as_raw()) { Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(), _ => 0 }
}
/// Unique per run, so this session never touches files left by one that crashed.
static SESSION: std::sync::LazyLock<u128> = std::sync::LazyLock::new(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()));
fn backup_name(id: u64) -> String { format!("{}-{id}", *SESSION) }
fn recovery_dir() -> PathBuf { crate::settings::dir().join("recovery") }
fn find_recovery() -> Vec<(PathBuf, String)> {
    std::fs::read_dir(recovery_dir()).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "pdf")).map(|p| { let n = std::fs::read_to_string(p.with_extension("txt")).unwrap_or("Recovered.pdf".into()); (p, n) }).collect()).unwrap_or_default()
}
pub fn drop_recovery(p: &Path) { let _ = std::fs::remove_file(p); let _ = std::fs::remove_file(p.with_extension("txt")); }
fn forget_backup(id: u64) { drop_recovery(&recovery_dir().join(backup_name(id) + ".pdf")); }
