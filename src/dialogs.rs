//! Every modal window.
use crate::app::{App, file_name, load_any, stem};
use crate::edit::parse_range;
use crate::engine::*;
use crate::fonts::Style;
use crate::geom::{P, R};
use crate::settings::Sig;
use crate::structure::{FieldKind, Squeeze};
use crate::{shell, theme};
use eframe::egui::*;
use std::path::PathBuf;

pub enum Dlg {
    Error(String, String),
    Confirm { title: String, body: String, go: String, act: Option<Box<dyn FnOnce(&mut App) + Send>> },
    Password { path: Option<PathBuf>, name: String, data: Vec<u8>, text: String, bad: bool, recovered: bool },
    Close { id: u64, name: String },
    Crop { id: u64, page: usize, r: R, all: bool },
    Link { id: u64, page: usize, r: R, url: String },
    Field { id: u64, page: usize, r: R, kind: u8, name: String, options: String },
    Mark { id: u64, page: usize, top: f32, title: String },
    Rename { id: u64, path: Vec<usize>, title: String },
    Props { id: u64, old: [String; 4], v: [String; 4], fixed: [String; 4] },
    Protect { id: u64, open: String, again: String, owner: String, print: bool, copy: bool, modify: bool },
    Watermark { id: u64, text: String, range: String, size: f32, angle: f32, alpha: f32, color: [u8; 4], behind: bool },
    Header { id: u64, s: [String; 6], range: String, size: f32, start: u64 },
    Shrink { id: u64, how: Squeeze },
    Ocr { id: u64, langs: Vec<(String, String)>, lang: usize, all: bool },
    Extract { id: u64, range: String, split: bool },
    Split { id: u64, every: usize },
    Images { id: u64, range: String, dpi: f32, jpg: bool },
    Sign { tab: u8, ink: Vec<Vec<Pos2>>, text: String },
    Goto(String), Keys, About,
}
impl Dlg {
    pub fn confirm(t: &str, b: &str, go: &str, f: impl FnOnce(&mut App) + Send + 'static) -> Dlg { Dlg::Confirm { title: t.into(), body: b.into(), go: go.into(), act: Some(Box::new(f)) } }
    pub fn sign() -> Dlg { Dlg::Sign { tab: 0, ink: vec![], text: String::new() } }
}
#[derive(PartialEq)]
enum End { Stay, Shut }

fn buttons(ui: &mut Ui, ok: &str, risky: bool, enabled: bool) -> (bool, bool) {
    ui.add_space(10.);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let a = ui.add_enabled_ui(enabled, |ui| if risky { theme::danger(ui, ok) } else { theme::primary(ui, ok) }).inner.clicked();
        (a || (enabled && !risky && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.any())), ui.add(Button::new("Cancel").min_size(vec2(80., 32.))).clicked())
    }).inner
}
fn line(ui: &mut Ui, label: &str, s: &mut String, first: bool) -> Response {
    ui.label(label);
    let r = ui.add(TextEdit::singleline(s).desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)));
    let k = ui.scope_id().with(("first", label));
    if first && !ui.data(|d| d.get_temp::<bool>(k).unwrap_or(false)) { r.request_focus(); ui.data_mut(|d| d.insert_temp(k, true)); }
    r
}
fn secret(ui: &mut Ui, label: &str, s: &mut String, first: bool) {
    ui.label(label);
    let r = ui.add(TextEdit::singleline(s).password(true).desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)));
    let k = ui.scope_id().with(("first", label));
    if first && !ui.data(|d| d.get_temp::<bool>(k).unwrap_or(false)) { r.request_focus(); ui.data_mut(|d| d.insert_temp(k, true)); }
}
fn range_row(ui: &mut Ui, s: &mut String) { ui.horizontal(|ui| { ui.label("Pages"); ui.add(TextEdit::singleline(s).desired_width(130.)); theme::dim(ui, "all, or 1-3, 5"); }); }

pub fn show(app: &mut App, ctx: &Context) {
    let Some(mut d) = app.dlg.take() else { return };
    let wide = match &d { Dlg::Sign { .. } => 480., Dlg::Header { .. } | Dlg::Keys => 500., _ => 380. };
    // A fresh id per kind of dialog, so focus and field state never leak between them.
    let id = Id::unique("modal").with(std::mem::discriminant(&d));
    let m = Modal::new(id).frame(Frame::popup(&ctx.global_style()).inner_margin(22)).show(ctx, |ui| { ui.set_width(wide); ui.spacing_mut().item_spacing.y = 8.; body(app, ui, &mut d) });
    let must = matches!(d, Dlg::Close { .. });
    if m.inner == End::Shut || (m.should_close() && !must) || (must && ctx.input(|i| i.key_pressed(Key::Escape))) {
        if must && m.inner != End::Shut { app.quit = false; }
        ctx.memory_mut(|m| m.data.remove_by_type::<bool>());
        if let Dlg::Password { .. } = d { if m.inner != End::Shut { app.opening = app.opening.saturating_sub(1); } }
        return;
    }
    if app.dlg.is_none() { app.dlg = Some(d); }
}

fn body(app: &mut App, ui: &mut Ui, d: &mut Dlg) -> End {
    let head = |ui: &mut Ui, s: &str| { ui.label(theme::bold(s, 18.)); };
    match d {
        Dlg::Error(t, b) => { head(ui, t); ui.label(b.as_str()); ui.add_space(8.); if ui.with_layout(Layout::right_to_left(Align::Min), |ui| theme::primary(ui, "OK")).inner.clicked() || ui.input(|i| i.key_pressed(Key::Enter)) { return End::Shut; } }
        Dlg::Confirm { title, body, go, act } => {
            head(ui, title); ui.label(body.as_str());
            let (ok, no) = buttons(ui, go, true, true);
            if ok { if let Some(f) = act.take() { f(app); } return End::Shut; }
            if no { return End::Shut; }
        }
        Dlg::Password { path, name, data, text, bad, recovered } => {
            head(ui, "This PDF is locked");
            let n = path.as_deref().map(file_name).unwrap_or(name.clone());
            ui.label(format!("Enter the password to open {n}."));
            let r = ui.add(TextEdit::singleline(text).password(true).desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)));
            if !r.has_focus() && text.is_empty() { r.request_focus(); }
            if *bad { ui.colored_label(theme::pal(ui.ctx()).warn, "That password didn't work. Check Caps Lock and try again."); }
            let (ok, no) = buttons(ui, "Unlock", false, !text.is_empty());
            if ok { app.open_bytes(path.take(), std::mem::take(name), std::mem::take(data), std::mem::take(text), *recovered); return End::Shut; }
            if no { app.opening = app.opening.saturating_sub(1); return End::Shut; }
        }
        Dlg::Close { id, name } => {
            head(ui, "Save your changes?");
            ui.label(format!("{name} has changes that haven't been saved."));
            ui.add_space(10.);
            let id = *id;
            return ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::primary(ui, "Save").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) { app.save(id, false, true); return End::Shut; }
                if ui.add(Button::new("Don't save").min_size(vec2(90., 32.))).clicked() { app.close(id); if app.quit { app.ctx.send_viewport_cmd(ViewportCommand::Close); } return End::Shut; }
                if ui.add(Button::new("Cancel").min_size(vec2(80., 32.))).clicked() { app.quit = false; return End::Shut; }
                End::Stay
            }).inner;
        }
        Dlg::Crop { id, page, r, all } => {
            head(ui, "Crop to this area?");
            ui.checkbox(all, "Apply to every page");
            theme::dim(ui, "Cropping hides what's outside the area but doesn't delete it. Use Protect › Mark for redaction to remove content for good.");
            let (ok, no) = buttons(ui, "Crop", false, true);
            if ok { let (p, r, all) = (*page, *r, *all); app.edit(*id, "Crop pages", None, move |d| { let v = if all { (0..d.count()).collect() } else { vec![p] }; d.crop(&v, r) }); return End::Shut; }
            if no { return End::Shut; }
        }
        Dlg::Link { id, page, r, url } => {
            head(ui, "Add a link");
            line(ui, "Web or mail address", url, true);
            let good = shell::safe_link(url) && url.trim().len() > 8;
            let (ok, no) = buttons(ui, "Add link", false, good);
            if ok { let (p, r, u) = (*page, *r, url.trim().to_string()); app.edit(*id, "Add link", Some(p), move |d| d.add_link(p, r, &u)); return End::Shut; }
            if no { return End::Shut; }
        }
        Dlg::Field { id, page, r, kind, name, options } => {
            head(ui, ["Add a text field", "Add a paragraph field", "Add a checkbox", "Add a dropdown"][*kind as usize]);
            line(ui, "Field name", name, true);
            if *kind == 3 { ui.label("Choices, one per line"); ui.add(TextEdit::multiline(options).desired_width(f32::INFINITY).desired_rows(4)); }
            let (ok, no) = buttons(ui, "Add field", false, !name.trim().is_empty());
            if ok {
                let k = match *kind { 0 => FieldKind::Text, 1 => FieldKind::Multiline, 2 => FieldKind::Check, _ => FieldKind::Combo(options.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()) };
                let (p, r, n) = (*page, *r, name.trim().replace('.', "_"));
                app.edit(*id, "Add form field", None, move |d| d.add_field(p, r, &n, &k));
                return End::Shut;
            }
            if no { return End::Shut; }
        }
        Dlg::Mark { id, page, top, title } => {
            head(ui, "Bookmark this place");
            line(ui, "Name", title, true);
            let (ok, no) = buttons(ui, "Add bookmark", false, !title.trim().is_empty());
            if ok { let (p, y, t) = (*page, *top, title.trim().to_string()); app.set.side = Some(1); app.edit(*id, "Add bookmark", None, move |d| d.add_mark(&t, p, y)); return End::Shut; }
            if no { return End::Shut; }
        }
        Dlg::Rename { id, path, title } => {
            head(ui, "Rename bookmark");
            line(ui, "Name", title, true);
            let (ok, no) = buttons(ui, "Rename", false, !title.trim().is_empty());
            if ok { let (p, t) = (path.clone(), title.trim().to_string()); app.edit(*id, "Rename bookmark", None, move |d| d.change_mark(&p, Some(&t))); return End::Shut; }
            if no { return End::Shut; }
        }
        Dlg::Props { id, old, v, fixed } => {
            head(ui, "Properties");
            for (i, k) in ["Title", "Author", "Subject", "Keywords"].iter().enumerate() { line(ui, k, &mut v[i], false); }
            if let Some(t) = app.tab(*id) {
                let (n, b, ver, s) = (t.n(), t.info.bytes, t.info.version, t.info.sizes[0]);
                let path = t.path.as_ref().map(|p| p.display().to_string()).unwrap_or("Not saved yet".into());
                Grid::new("props").num_columns(2).spacing([16., 5.]).show(ui, |ui| for (k, x) in [("Location", path), ("Pages", n.to_string()), ("Size", if b > 1 << 20 { format!("{:.1} MB", b as f64 / 1048576.) } else { format!("{:.0} KB", b as f64 / 1024.) }), ("Page size", format!("{:.0} × {:.0} mm", s.0 * 0.352778, s.1 * 0.352778)), ("PDF version", format!("{}.{}", ver / 10, ver % 10)), ("Made with", fixed[0].clone()), ("PDF producer", fixed[1].clone()), ("Created", date(&fixed[2])), ("Changed", date(&fixed[3]))] {
                    if x.is_empty() { continue; }
                    theme::dim(ui, k); ui.add(Label::new(x).wrap()); ui.end_row();
                });
            }
            let (ok, no) = buttons(ui, "Save properties", false, v != old);
            if ok { let v = v.clone(); app.edit(*id, "Change properties", None, move |d| { let [a, b, c, e] = v; d.set_meta(&[("Title", a), ("Author", b), ("Subject", c), ("Keywords", e)]) }); return End::Shut; }
            if no { return End::Shut; }
        }
        Dlg::Protect { id, open, again, owner, print, copy, modify } => {
            head(ui, "Protect with a password");
            secret(ui, "Password to open", open, true);
            secret(ui, "Type it again", again, false);
            let miss = !again.is_empty() && open != again;
            if miss { ui.colored_label(theme::pal(ui.ctx()).warn, "The two passwords don't match."); }
            ui.collapsing("Restrict what readers can do", |ui| {
                secret(ui, "Owner password, needed to change these limits", owner, false);
                ui.checkbox(print, "Allow printing"); ui.checkbox(copy, "Allow copying text"); ui.checkbox(modify, "Allow editing and comments");
                theme::dim(ui, "PDF apps honour these limits by convention. Only the opening password truly locks the file.");
            });
            theme::dim(ui, "There is no way to recover a forgotten password. Encryption is applied when you save.");
            let limits = !(*print && *copy && *modify);
            let good = open == again && (!open.is_empty() || !owner.is_empty()) && (!limits || (!owner.is_empty() && owner != open));
            if limits && (owner.is_empty() || owner == open) { ui.colored_label(theme::pal(ui.ctx()).warn, "Limits need an owner password that differs from the opening one."); }
            let (ok, no) = buttons(ui, "Protect", false, good);
            if ok { let (a, b, p, c, m) = (open.clone(), owner.clone(), *print, *copy, *modify); app.edit_then(*id, "Set password", None, move |d| d.protect(&a, &b, p, c, m), |app| app.toast("Protected. Save to apply it to the file.".into())); return End::Shut; }
            if no { return End::Shut; }
        }
        Dlg::Watermark { id, text, range, size, angle, alpha, color, behind } => {
            head(ui, "Add a watermark");
            line(ui, "Text", text, true);
            Grid::new("wm").num_columns(2).spacing([16., 8.]).show(ui, |ui| {
                ui.label("Size"); ui.add(DragValue::new(size).range(6.0..=300.).suffix(" pt")); ui.end_row();
                ui.label("Angle"); ui.add(DragValue::new(angle).range(-180.0..=180.).suffix("°")); ui.end_row();
                ui.label("Strength"); ui.add(Slider::new(alpha, 5.0..=100.).suffix("%")); ui.end_row();
                ui.label("Colour"); let mut c = Color32::from_rgb(color[0], color[1], color[2]); if ui.color_edit_button_srgba(&mut c).changed() { *color = [c.r(), c.g(), c.b(), 255]; } ui.end_row();
            });
            range_row(ui, range);
            ui.checkbox(behind, "Place behind the page content");
            let n = app.tab(*id).map_or(1, |t| t.n());
            let pages = parse_range(range, n);
            if let Err(e) = &pages { ui.colored_label(theme::pal(ui.ctx()).warn, e); }
            let (ok, no) = buttons(ui, "Add watermark", false, pages.is_ok() && !text.trim().is_empty());
            if ok { let st = Style { family: "Arial".into(), bold: true, italic: false, size: *size, color: [color[0], color[1], color[2], (*alpha * 2.55) as u8] }; let (t, v, a, b) = (text.clone(), pages.unwrap(), *angle, *behind); app.edit(*id, "Watermark", None, move |d| d.watermark(&v, &t, &st, a, b)); return End::Shut; }
            if no { return End::Shut; }
        }
        Dlg::Header { id, s, range, size, start } => {
            head(ui, "Header and footer");
            Grid::new("hf").num_columns(4).spacing([8., 8.]).show(ui, |ui| {
                ui.label(""); for t in ["Left", "Centre", "Right"] { theme::dim(ui, t); } ui.end_row();
                for (r, n) in ["Top", "Bottom"].iter().enumerate() { ui.label(*n); for c in 0..3 { ui.add_sized([138., 28.], TextEdit::singleline(&mut s[r * 3 + c])); } ui.end_row(); }
            });
            theme::dim(ui, "{page}, {pages}, {date} and {bates} are filled in on each page.");
            ui.horizontal(|ui| { ui.label("Text size"); ui.add(DragValue::new(size).range(5.0..=48.).suffix(" pt")); ui.add_space(12.); ui.label("Bates numbers start at"); ui.add(DragValue::new(start).range(0..=99_999_999u64)); });
            range_row(ui, range);
            let pages = parse_range(range, app.tab(*id).map_or(1, |t| t.n()));
            if let Err(e) = &pages { ui.colored_label(theme::pal(ui.ctx()).warn, e); }
            let (ok, no) = buttons(ui, "Add", false, pages.is_ok() && s.iter().any(|x| !x.trim().is_empty()));
            if ok { let (s, v, z, b) = (s.clone(), pages.unwrap(), *size, *start); app.edit(*id, "Header and footer", None, move |d| d.header_footer(&v, &s, &Style { size: z, ..Default::default() }, 36., &shell::today(), (b, 6))); return End::Shut; }
            if no { return End::Shut; }
        }
        Dlg::Shrink { id, how } => {
            head(ui, "Reduce file size");
            for (h, n, x) in [(Squeeze::Light, "Best quality", "Large photos are reduced slightly"), (Squeeze::Balanced, "Balanced", "Good for email and screens"), (Squeeze::Small, "Smallest", "Photos lose visible detail")] { ui.horizontal(|ui| { ui.radio_value(how, h, n); theme::dim(ui, x); }); }
            theme::dim(ui, "Saves a smaller copy. Your open document stays as it is.");
            let (ok, no) = buttons(ui, "Save smaller copy", false, true);
            if ok {
                let (id, how) = (*id, *how);
                let name = app.tab(id).map(|t| stem(&t.name)).unwrap_or_default();
                app.pick_save(name + " (small).pdf", "pdf", None, move |app, p| {
                    if app.tabs.iter().any(|t| t.path.as_deref() == Some(&p)) { return app.fail("Choose another name", "That file is open. Save the smaller copy under a different name.".into()); }
                    if let Some(t) = app.tab(id) { t.busy = Some("Reducing size".into()); }
                    app.job(move |e| { let d = e.doc(id)?; let a = d.bytes()?.len(); let b = d.compress(how)?; write_safely(&p, &b)?; Ok((a, b.len(), p)) }, move |app, r: Res<(usize, usize, PathBuf)>| {
                        if let Some(t) = app.tab(id) { t.busy = None; }
                        match r { Ok((a, b, p)) => app.toast_file(if b * 100 > a * 98 { "This file is already about as small as it gets.".into() } else { format!("{:.1} MB → {:.1} MB ({}% smaller)", a as f64 / 1e6, b as f64 / 1e6, 100 - b * 100 / a) }, p), Err(e) => app.fail("Couldn't reduce the size", e) }
                    });
                });
                return End::Shut;
            }
            if no { return End::Shut; }
        }
        Dlg::Ocr { id, langs, lang, all } => {
            head(ui, "Recognize text");
            ui.label("Reads scanned pages so you can search, select and copy their text. The pages keep their look, and everything happens on this computer.");
            if langs.is_empty() { ui.label("Windows has no text recognition installed. Add a language in Settings › Time & language."); }
            else { ComboBox::from_label("Language").selected_text(langs[*lang].1.clone()).show_ui(ui, |ui| for (i, l) in langs.iter().enumerate() { ui.selectable_value(lang, i, &l.1); }); }
            ui.checkbox(all, "Include pages that already have text");
            let (ok, no) = buttons(ui, "Recognize", false, !langs.is_empty());
            if ok { ocr(app, *id, langs[*lang].0.clone(), *all); return End::Shut; }
            if no { return End::Shut; }
        }
        Dlg::Extract { id, range, .. } => {
            head(ui, "Save pages as a new PDF");
            range_row(ui, range);
            let pages = parse_range(range, app.tab(*id).map_or(1, |t| t.n()));
            if let Err(e) = &pages { ui.colored_label(theme::pal(ui.ctx()).warn, e); }
            let (ok, no) = buttons(ui, "Extract", false, pages.is_ok());
            if ok { let (id, v) = (*id, pages.unwrap()); let n = app.tab(id).map(|t| stem(&t.name)).unwrap_or_default(); app.build(format!("{n} (pages {range}).pdf").replace([':', '/', '\\'], "-"), move |e| e.doc(id)?.extract(&v)); return End::Shut; }
            if no { return End::Shut; }
        }
        Dlg::Split { id, every } => {
            head(ui, "Split into several files");
            let n = app.tab(*id).map_or(1, |t| t.n());
            ui.horizontal(|ui| { ui.label("Pages in each file"); ui.add(DragValue::new(every).range(1..=n)); });
            theme::dim(ui, format!("Creates {} files in the folder you choose.", n.div_ceil(*every)));
            let (ok, no) = buttons(ui, "Choose folder", false, true);
            if ok {
                let (id, k) = (*id, *every);
                let base = app.tab(id).map(|t| stem(&t.name)).unwrap_or_default();
                app.side(|| rfd::FileDialog::new().set_title("Save the parts in").pick_folder(), move |app, f| if let Some(f) = f {
                    app.job(move |e| { let d = e.doc(id)?; let n = d.count(); let mut c = 0; for a in (0..n).step_by(k) { let b = (a + k).min(n); let p = free_name(&f, &format!("{base} {}", if b - a == 1 { format!("p{}", a + 1) } else { format!("p{}-{b}", a + 1) }), "pdf"); d.extract(&(a..b).collect::<Vec<_>>())?.save(&p)?; c += 1; } Ok((c, f)) }, |app, r: Res<(usize, PathBuf)>| match r { Ok((c, f)) => app.toast_file(format!("Saved {c} files"), f), Err(e) => app.fail("Couldn't split", e) });
                });
                return End::Shut;
            }
            if no { return End::Shut; }
        }
        Dlg::Images { id, range, dpi, jpg } => {
            head(ui, "Export pages as images");
            range_row(ui, range);
            ui.horizontal(|ui| { ui.radio_value(jpg, false, "PNG"); ui.radio_value(jpg, true, "JPEG"); });
            ui.horizontal(|ui| { ui.label("Resolution"); ui.add(DragValue::new(dpi).range(36.0..=600.).suffix(" dpi")); });
            let pages = parse_range(range, app.tab(*id).map_or(1, |t| t.n()));
            if let Err(e) = &pages { ui.colored_label(theme::pal(ui.ctx()).warn, e); }
            let (ok, no) = buttons(ui, "Choose folder", false, pages.is_ok());
            if ok {
                let (id, v, dpi, jpg) = (*id, pages.unwrap(), *dpi, *jpg);
                let base = app.tab(id).map(|t| stem(&t.name)).unwrap_or_default();
                app.side(|| rfd::FileDialog::new().set_title("Save images in").pick_folder(), move |app, f| if let Some(f) = f { images(app, id, v, 0, dpi, jpg, f, base) });
                return End::Shut;
            }
            if no { return End::Shut; }
        }
        Dlg::Sign { tab, ink, text } => {
            head(ui, "New signature");
            ui.horizontal(|ui| { for (i, n) in ["Draw", "Type", "Image"].iter().enumerate() { ui.selectable_value(tab, i as u8, *n); } });
            match *tab {
                0 => {
                    let (r, resp) = ui.allocate_exact_size(vec2(480., 170.), Sense::drag());
                    ui.painter().rect(r, 8., Color32::WHITE, Stroke::new(1., theme::pal(ui.ctx()).line), StrokeKind::Inside);
                    ui.painter().hline(Rangef::new(r.left() + 24., r.right() - 24.), r.bottom() - 40., Stroke::new(1., Color32::from_gray(200)));
                    if ink.is_empty() { ui.painter().text(r.center(), Align2::CENTER_CENTER, "Sign here with your mouse, pen or finger", FontId::proportional(13.), Color32::from_gray(140)); }
                    if resp.drag_started() { ink.push(vec![]); }
                    if resp.dragged() { if let (Some(p), Some(l)) = (resp.interact_pointer_pos(), ink.last_mut()) { let q = (r.clamp(p) - r.min).to_pos2(); if l.last() != Some(&q) { l.push(q); } } }
                    for l in ink.iter() { ui.painter().line(l.iter().map(|p| r.min + p.to_vec2()).collect(), Stroke::new(2.4, Color32::from_rgb(18, 32, 84))); }
                    if !ink.is_empty() && ui.button("Clear").clicked() { ink.clear(); }
                }
                1 => { line(ui, "Your name", text, true); if !text.is_empty() { let f = app.page_font(ui.ctx(), &Style { family: "Segoe Script".into(), ..Default::default() }); ui.add_space(6.); ui.label(RichText::new(text.as_str()).font(FontId::new(34., f)).color(theme::pal(ui.ctx()).text)); } }
                _ => { ui.label("Use a photo or scan of your signature. A PNG with a transparent background looks best."); }
            }
            let ready = match *tab { 0 => ink.iter().any(|l| l.len() > 3), 1 => !text.trim().is_empty(), _ => true };
            let (ok, no) = buttons(ui, if *tab == 2 { "Choose image" } else { "Use signature" }, false, ready);
            if ok {
                match *tab {
                    0 => {
                        let all: Vec<Pos2> = ink.iter().flatten().copied().collect();
                        let b = Rect::from_points(&all).expand(2.);
                        let v: Vec<Vec<P>> = ink.iter().filter(|l| l.len() > 1).map(|l| l.iter().map(|p| ((p.x - b.left()) / b.width(), (p.y - b.top()) / b.height())).collect()).collect();
                        use_sig(app, Sig::Ink(v, b.width() / b.height()));
                    }
                    1 => use_sig(app, Sig::Typed(text.trim().into())),
                    _ => app.pick("Choose your signature image", &[("Images", crate::app::IMG)], false, |app, v| if let Some(p) = v.into_iter().next() {
                        // Keep our own copy so moving the original doesn't lose the signature.
                        let to = free_name(&crate::settings::dir(), "signature", &p.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or("png".into()));
                        let _ = std::fs::create_dir_all(crate::settings::dir());
                        match std::fs::copy(&p, &to) { Ok(_) => use_sig(app, Sig::Image(to)), Err(e) => app.toast(format!("That image couldn't be saved: {e}")) }
                    }),
                }
                return End::Shut;
            }
            if no { return End::Shut; }
        }
        Dlg::Goto(s) => {
            head(ui, "Go to page");
            let n = app.tabs.get(app.cur).map_or(1, |t| t.n());
            line(ui, &format!("Page number, 1 to {n}"), s, true);
            let v = s.trim().parse::<usize>().ok().filter(|v| (1..=n).contains(v));
            let (ok, no) = buttons(ui, "Go", false, v.is_some());
            if ok { let c = app.cur; if let Some(t) = app.tabs.get_mut(c) { t.go(v.unwrap() - 1, None); } return End::Shut; }
            if no { return End::Shut; }
        }
        Dlg::Keys => {
            head(ui, "Keyboard shortcuts");
            Grid::new("keys").num_columns(4).spacing([14., 6.]).show(ui, |ui| for (i, (k, x)) in [("Ctrl+O", "Open"), ("Ctrl+S", "Save"), ("Ctrl+Shift+S", "Save as"), ("Ctrl+P", "Print"), ("Ctrl+F", "Search"), ("F3 / Shift+F3", "Next / previous match"), ("Ctrl+Z / Ctrl+Y", "Undo / redo"), ("Ctrl+C", "Copy selected text"), ("Ctrl+G", "Go to page"), ("Alt+Left", "Back after a link"), ("Ctrl +/−, Ctrl+wheel", "Zoom"), ("Ctrl+0 / 1 / 2", "100% / width / page"), ("Delete", "Remove selection"), ("Ctrl+Enter", "Finish typing"), ("F11", "Full screen"), ("Ctrl+Tab / Ctrl+W", "Next tab / close")].iter().enumerate() { ui.label(theme::bold(*k, 13.)); ui.label(*x); if i % 2 == 1 { ui.end_row(); } });
            if ui.with_layout(Layout::right_to_left(Align::Min), |ui| theme::primary(ui, "Done")).inner.clicked() { return End::Shut; }
        }
        Dlg::About => {
            head(ui, &format!("Quire PDF {}", env!("CARGO_PKG_VERSION")));
            ui.label("A fast PDF viewer and editor. Free and open source under the MIT licence: anyone may use, change and share it.");
            ui.label("No account, no ads, no tracking. Quire has no network code, so your documents never leave this computer.");
            theme::dim(ui, "Built with PDFium, egui, lopdf, rustybuzz and Lucide icons. Their licences are in the installation folder.");
            if ui.with_layout(Layout::right_to_left(Align::Min), |ui| theme::primary(ui, "Done")).inner.clicked() { return End::Shut; }
        }
    }
    let _ = load_any;
    End::Stay
}

fn use_sig(app: &mut App, s: Sig) { app.set.sigs.push(s); app.set.save(); let (n, c) = (app.set.sigs.len() - 1, app.cur); if let Some(t) = app.tabs.get_mut(c) { t.tool = Tool::Sign(n); } }
use crate::tab::Tool;
fn free_name(dir: &std::path::Path, base: &str, ext: &str) -> PathBuf { (0..).map(|i| dir.join(if i == 0 { format!("{base}.{ext}") } else { format!("{base} ({i}).{ext}") })).find(|p| !p.exists()).unwrap() }
/// "D:20261226153000+02'00'" → "2026-12-26 15:30"
fn date(s: &str) -> String { let d: String = s.trim_start_matches("D:").chars().take_while(|c| c.is_ascii_digit()).collect(); if d.len() >= 12 { format!("{}-{}-{} {}:{}", &d[..4], &d[4..6], &d[6..8], &d[8..10], &d[10..12]) } else { s.to_string() } }

fn images(app: &mut App, id: u64, v: Vec<usize>, k: usize, dpi: f32, jpg: bool, dir: PathBuf, base: String) {
    let Some(&p) = v.get(k) else { if let Some(t) = app.tab(id) { t.busy = None; } return app.toast_file(format!("Saved {} image{}", v.len(), if v.len() == 1 { "" } else { "s" }), dir); };
    if let Some(t) = app.tab(id) { t.busy = Some(format!("Exporting {} of {}", k + 1, v.len())); }
    let (d2, b2) = (dir.clone(), base.clone());
    app.job(move |e| {
        let i = crate::export::to_rgb(&e.doc(id)?.image(p, dpi, 14000)?);
        let f = free_name(&d2, &format!("{b2} p{}", p + 1), if jpg { "jpg" } else { "png" });
        if jpg { write_safely(&f, &crate::edit::jpeg(&i, 90)?) } else { i.save(&f).map_err(|e| e.to_string()) }
    }, move |app, r| match r { Ok(_) => images(app, id, v, k + 1, dpi, jpg, dir, base), Err(e) => { if let Some(t) = app.tab(id) { t.busy = None; } app.fail("Couldn't export", e) } });
}
/// Read each page off the engine thread, then add all the text in one undoable step.
fn ocr(app: &mut App, id: u64, lang: String, all: bool) {
    type Words = Vec<(String, f32, f32, f32, f32)>;
    fn next(app: &mut App, id: u64, lang: String, all: bool, p: usize, mut got: Vec<(usize, Words)>) {
        let Some(t) = app.tab(id) else { return };
        if p >= t.n() {
            t.busy = None;
            let n: usize = got.iter().map(|g| g.1.len()).sum();
            if n == 0 { return app.toast("No new text was found.".into()); }
            let m = got.len();
            return app.edit_then(id, "Recognize text", None, move |d| { for (p, w) in &got { d.text_layer(*p, w)?; } Ok(()) }, move |app| app.toast(format!("Added {n} words on {m} page{}. You can now search and copy them.", if m == 1 { "" } else { "s" })));
        }
        t.busy = Some(format!("Reading page {} of {}", p + 1, t.n()));
        let l = lang.clone();
        app.job(move |e| { let d = e.doc(id)?; let has = d.page_data(p)?.chars.iter().filter(|c| !c.c.is_whitespace()).count() > 8; if has && !all { return Ok(None); } let g = d.geom(p)?.size(); Ok(Some((d.image(p, 300., crate::ocr::max_side())?, g))) }, move |app, r: Res<Option<(Rendered, (f32, f32))>>| match r {
            Ok(None) => next(app, id, lang, all, p + 1, got),
            Ok(Some((img, (w, h)))) => app.side(move || crate::ocr::read(&img, &l), move |app, r| match r {
                Ok(v) => { if !v.is_empty() { got.push((p, v.into_iter().map(|(t, x, y, a, b)| (t, x * w, y * h, a * w, b * h)).collect())); } next(app, id, lang, all, p + 1, got) }
                Err(e) => { if let Some(t) = app.tab(id) { t.busy = None; } app.fail("Couldn't recognize text", e) }
            }),
            Err(e) => { if let Some(t) = app.tab(id) { t.busy = None; } app.fail("Couldn't recognize text", e) }
        });
    }
    next(app, id, lang, all, 0, vec![]);
}
