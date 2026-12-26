//! Start screen, sidebar, and the page grid used for reordering.
use crate::app::App;
use crate::engine::*;
use crate::tab::*;
use crate::theme::{self, tool};
use crate::{icons, shell};
use eframe::egui::*;

pub fn home(app: &mut App, ui: &mut Ui) {
    let p = theme::pal(ui.ctx());
    let hover = !ui.input(|i| i.raw.hovered_files.is_empty());
    if hover { ui.painter().rect_stroke(ui.max_rect().shrink(12.), 10., Stroke::new(2., p.accent), StrokeKind::Inside); }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let w = 640f32.min(ui.available_width() - 48.);
        let pad = (ui.available_width() - w) / 2.;
        ui.horizontal(|ui| { ui.add_space(pad); ui.vertical(|ui| {
            ui.set_width(w);
            ui.add_space(56.);
            ui.label(theme::bold("Open a PDF", 28.));
            theme::dim(ui, "Drop a file anywhere in this window, or choose one.");
            ui.add_space(14.);
            ui.horizontal_wrapped(|ui| {
                if theme::primary(ui, "Open file").clicked() { app.open_dialog(); }
                if ui.add(Button::new("New blank PDF").min_size(vec2(0., 32.))).clicked() { app.build("Untitled.pdf".into(), |_| Doc::blank((595., 842.))); }
                if ui.add(Button::new("Combine files").min_size(vec2(0., 32.))).clicked() { app.combine(); }
            });
            if !app.recover.is_empty() {
                ui.add_space(20.);
                Frame::NONE.fill(p.soft).corner_radius(8).inner_margin(14).show(ui, |ui| {
                    ui.set_width(w - 28.);
                    ui.label(theme::bold("Unsaved work was recovered", 14.));
                    let mut done = None;
                    for (i, (f, n)) in app.recover.iter().enumerate() { ui.horizontal(|ui| { ui.label(n); if ui.button("Open").clicked() { done = Some((i, true)); } if ui.button("Discard").clicked() { done = Some((i, false)); } let _ = f; }); }
                    if let Some((i, open)) = done {
                        let (f, n) = app.recover.remove(i);
                        if open { if let Ok(b) = std::fs::read(&f) { app.opening += 1; app.open_bytes(None, n, b, String::new(), true); } }
                        crate::app::drop_recovery(&f);
                    }
                });
            }
            if !app.is_default && !app.set.hide_default_tip {
                ui.add_space(20.);
                Frame::NONE.fill(p.hover).corner_radius(8).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| ui.horizontal(|ui| {
                    ui.label("Open every PDF with Quire?");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(Button::new("Not now").frame(false)).clicked() { app.set.hide_default_tip = true; }
                        if ui.button("Make default").clicked() { app.make_default(); }
                    });
                }));
            }
            if !app.set.recent.is_empty() {
                ui.add_space(30.);
                ui.label(theme::bold("Recent", 15.));
                ui.add_space(2.);
                let mut act = None;
                for (i, r) in app.set.recent.iter().enumerate() {
                    let (rect, resp) = ui.allocate_exact_size(vec2(w, 46.), Sense::click());
                    let name = crate::app::file_name(&r.path);
                    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                    if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(rect, 7., p.hover); }
                    let c = ui.painter().with_clip_rect(rect.with_max_x(rect.right() - 60.));
                    ui.painter().text(pos2(rect.left() + 20., rect.center().y), Align2::CENTER_CENTER, icons::FILE_TEXT, FontId::new(19., FontFamily::Name("icons".into())), p.accent);
                    c.text(pos2(rect.left() + 42., rect.top() + 14.), Align2::LEFT_CENTER, name, FontId::proportional(14.), p.text);
                    c.text(pos2(rect.left() + 42., rect.top() + 32.), Align2::LEFT_CENTER, r.path.parent().map(|p| p.display().to_string()).unwrap_or_default(), FontId::proportional(11.5), p.dim);
                    if r.page > 0 { ui.painter().text(pos2(rect.right() - 10., rect.center().y), Align2::RIGHT_CENTER, format!("p. {}", r.page + 1), FontId::proportional(12.), p.dim); }
                    if resp.clicked() { act = Some((i, true)); }
                    resp.context_menu(|ui| { if ui.button("Show in folder").clicked() { shell::show_in_folder(&r.path); } if ui.button("Remove from this list").clicked() { act = Some((i, false)); } });
                }
                if let Some((i, open)) = act { if open { let p = app.set.recent[i].path.clone(); app.open(p); } else { app.set.recent.remove(i); } }
            }
            ui.add_space(40.);
        }); });
    });
}

pub fn side(app: &mut App, ui: &mut Ui, t: &mut Tab) {
    let p = theme::pal(ui.ctx());
    Panel::left("rail").exact_size(42.).resizable(false).show_separator_line(true).frame(Frame::NONE.fill(p.strip).inner_margin(Margin { left: 5, right: 4, top: 8, bottom: 4 })).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.;
        for (n, i, tip) in [(0u8, icons::LAYOUT_GRID, "Pages"), (1, icons::BOOKMARK, "Bookmarks"), (2, icons::MESSAGE_SQUARE, "Comments"), (3, icons::SEARCH, "Search")] {
            if tool(ui, i, "", app.set.side == Some(n), true, tip).clicked() { app.set.side = if app.set.side == Some(n) { None } else { Some(n) }; }
        }
    });
    let Some(which) = app.set.side else { return };
    let r = Panel::left("side").default_size(app.set.side_w).size_range(150.0..=460.0).resizable(true).frame(Frame::NONE.fill(p.strip).inner_margin(Margin { left: 8, right: 4, top: 8, bottom: 0 })).show(ui, |ui| match which {
        0 => { ui.label(theme::bold("Pages", 14.)); let w = (ui.available_width() - 34.).clamp(80., 170.); grid(app, ui, t, w, false) }
        1 => bookmarks(app, ui, t),
        2 => comments(app, ui, t),
        _ => search(app, ui, t),
    });
    app.set.side_w = r.response.rect.width();
}

/// Thumbnails, virtualised so thousands of pages stay smooth. Drag to reorder.
pub fn grid(app: &mut App, ui: &mut Ui, t: &mut Tab, w: f32, big: bool) {
    let p = theme::pal(ui.ctx());
    let ppp = ui.ctx().pixels_per_point();
    let n = t.n();
    let cell = vec2(w + 18., w * 1.32 + 34.);
    let avail = ui.available_width() - 14.;
    let cols = if big { ((avail / cell.x) as usize).max(1) } else { 1 };
    let left = ((avail - cols as f32 * cell.x) / 2.).max(0.);
    let mods = ui.input(|i| i.modifiers);
    let mut wants = vec![];
    let mut mv: Option<usize> = None;
    let out = ScrollArea::vertical().id_salt((t.id, big)).auto_shrink(false).show_viewport(ui, |ui, vp| {
        ui.set_height(cell.y * n.div_ceil(cols) as f32 + 12.);
        let o = ui.max_rect().min + vec2(left, 6.);
        let (a, b) = ((vp.top() / cell.y) as usize * cols, (((vp.bottom() / cell.y) as usize + 1) * cols).min(n));
        let at = |i: usize| Rect::from_min_size(o + vec2((i % cols) as f32 * cell.x, (i / cols) as f32 * cell.y), cell);
        // Keep the current page's thumbnail in view while reading.
        let seen = ui.scope_id().with("seen");
        if !big && ui.data(|d| d.get_temp::<usize>(seen)) != Some(t.page) { ui.data_mut(|d| d.insert_temp(seen, t.page)); let r = at(t.page); if !vp.expand(-20.).y_range().contains(r.center().y - o.y) { ui.scroll_to_rect(r, None); } }
        for i in a..b {
            let c = at(i);
            let s = t.size(i);
            let k = ((c.width() - 18.) / s.x).min((c.height() - 34.) / s.y);
            let pg = Rect::from_center_size(pos2(c.center().x, c.top() + (c.height() - 26.) / 2. + 2.), s * k);
            let r = ui.interact(c, ui.scope_id().with(("pg", i)), Sense::click_and_drag());
            let (on, cur) = (t.pages.contains(&i), i == t.page && !big);
            r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, format!("Page {}", i + 1)));
            if on || cur || r.hovered() { ui.painter().rect_filled(c.shrink(2.), 7., if on || cur { p.soft } else { p.hover }); }
            ui.painter().rect_filled(pg, 0., if app.set.night { Color32::from_rgb(22, 22, 22) } else { Color32::WHITE });
            let full = [(pg.width() * ppp).round().max(1.) as i32, (pg.height() * ppp).round().max(1.) as i32];
            let want = Want { doc: t.id, page: i, rev: t.revs[i], full, clip: [0, 0, full[0], full[1]], turn: t.turn, night: app.set.night, thumb: true };
            match t.thumbs.get(&i) { Some(x) => { if let Some(tx) = &x.tex { ui.painter().image(tx.id(), pg, Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)), Color32::WHITE); } if x.want != want && (x.want.rev != want.rev || x.want.night != want.night || x.want.turn != want.turn || (x.want.full[0] - full[0]).abs() > full[0] / 5) { wants.push(want); } } None => wants.push(want) }
            ui.painter().rect_stroke(pg, 0., Stroke::new(if on || cur { 1.5 } else { 1. }, if on || cur { p.accent } else { p.line }), StrokeKind::Outside);
            ui.painter().text(pos2(c.center().x, c.bottom() - 13.), Align2::CENTER_CENTER, format!("{}", i + 1), FontId::proportional(12.), if on || cur { p.accent } else { p.dim });
            if r.clicked() {
                if mods.shift { let (x, y) = (t.anchor.min(i), t.anchor.max(i)); t.pages = (x..=y).collect(); }
                else if mods.command { if !t.pages.remove(&i) { t.pages.insert(i); } t.anchor = i; }
                else { t.pages = if big { [i].into() } else { Default::default() }; t.anchor = i; if !big { t.go(i, None); } }
            }
            if big && r.double_clicked() { t.mode = Mode::Read; t.tool = Tool::Select; t.go(i, None); }
            if r.drag_started_by(PointerButton::Primary) { if !t.pages.contains(&i) { t.pages = [i].into(); t.anchor = i; } r.dnd_set_drag_payload(t.id); }
            r.context_menu(|ui| {
                if !t.pages.contains(&i) { t.pages = [i].into(); }
                let v: Vec<usize> = t.pages.iter().copied().collect();
                let id = t.id;
                if ui.button("Rotate right").clicked() { let v = v.clone(); app.edit(id, "Rotate pages", None, move |d| d.rotate_pages(&v, 1)); }
                if ui.button("Rotate left").clicked() { let v = v.clone(); app.edit(id, "Rotate pages", None, move |d| d.rotate_pages(&v, -1)); }
                if ui.button("Duplicate").clicked() { let v = v.clone(); app.edit(id, "Duplicate pages", None, move |d| d.duplicate(&v)); }
                if ui.button("Save as a new PDF…").clicked() { app.dlg = Some(crate::dialogs::Dlg::Extract { id, range: crate::app::compact(&v), split: false }); }
                if ui.button("Insert blank page after").clicked() { let s = t.info.sizes[i]; app.edit(id, "Insert page", None, move |d| d.insert_blank(i + 1, s)); }
                ui.separator();
                if ui.add_enabled(v.len() < n, Button::new("Delete")).clicked() { t.pages.clear(); app.edit(id, "Delete pages", None, move |d| d.delete_pages(&v)); }
            });
        }
        // Drop marker
        if DragAndDrop::payload::<u64>(ui.ctx()).is_some_and(|x| *x == t.id) {
            if let Some(q) = ui.input(|i| i.pointer.hover_pos()).filter(|q| ui.clip_rect().contains(*q)) {
                let row = (((q.y - o.y) / cell.y).max(0.) as usize).min(n.div_ceil(cols) - 1);
                let ins = if cols == 1 { (((q.y - o.y) / cell.y).round().max(0.) as usize).min(n) } else { (row * cols + (((q.x - o.x) / cell.x).round().max(0.) as usize).min(cols)).min(n) };
                let st = Stroke::new(3., p.accent);
                if cols == 1 { let y = o.y + ins as f32 * cell.y; ui.painter().hline(Rangef::new(o.x, o.x + cell.x), y, st); }
                else { let (c, x) = if ins % cols == 0 && ins / cols > row { (at(ins - 1), 1.) } else { (at(ins.min(n - 1)), if ins >= n { 1. } else { 0. }) }; ui.painter().vline(c.left() + x * c.width(), c.y_range(), st); }
                let edge = if q.y < ui.clip_rect().top() + 30. { 12. } else if q.y > ui.clip_rect().bottom() - 30. { -12. } else { 0. };
                if edge != 0. { ui.scroll_with_delta(vec2(0., edge)); ui.ctx().request_repaint(); }
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                if ui.input(|i| i.pointer.any_released()) { mv = Some(ins); }
            }
            if ui.input(|i| i.pointer.any_released()) { DragAndDrop::clear_payload(ui.ctx()); }
        }
    });
    let _ = out;
    app.wants.extend(wants);
    if t.thumbs.len() > 600 { let c = t.page; t.thumbs.retain(|i, _| i.abs_diff(c) < 250); }
    if let Some(ins) = mv {
        let v: Vec<usize> = t.pages.iter().copied().collect();
        let dest = ins - v.iter().filter(|x| **x < ins).count();
        if !v.iter().enumerate().all(|(k, x)| *x == dest + k) {
            let (id, m) = (t.id, v.len());
            app.edit_then(id, "Move pages", None, move |d| d.move_pages(&v, dest), move |app| if let Some(t) = app.tab(id) { t.pages = (dest..dest + m).collect(); t.anchor = dest; });
        }
    }
}

fn bookmarks(app: &mut App, ui: &mut Ui, t: &mut Tab) {
    ui.horizontal(|ui| {
        ui.label(theme::bold("Bookmarks", 14.));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| if tool(ui, icons::PLUS, "", false, true, "Bookmark this page").clicked() { let (id, p) = (t.id, t.page); let top = t.page_data(p).map_or(10000., |d| d.geom.bx.t); app.dialog_mark(id, p, top); });
    });
    if t.info.marks.is_empty() { theme::dim(ui, "No bookmarks yet. Use + to bookmark the page you're on."); return; }
    let mut go = None;
    let mut act = None;
    fn list(ui: &mut Ui, v: &[Mark], path: &mut Vec<usize>, go: &mut Option<Target>, act: &mut Option<(Vec<usize>, Option<String>)>) {
        for (i, m) in v.iter().enumerate() {
            path.push(i);
            let mut row = |ui: &mut Ui| {
                let r = ui.add(Button::new(if m.title.is_empty() { "(untitled)" } else { &m.title }).frame(false).truncate());
                if r.clicked() { *go = m.to.clone(); }
                r.context_menu(|ui| { if ui.button("Rename…").clicked() { *act = Some((path.clone(), Some(m.title.clone()))); } if ui.button("Delete").clicked() { *act = Some((path.clone(), None)); } });
            };
            if m.kids.is_empty() { ui.horizontal(|ui| { ui.add_space(20.); row(ui); }); }
            else { collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), ui.scope_id().with((path.len(), i, &m.title)), path.len() < 2 && v.len() < 40).show_header(ui, |ui| row(ui)).body(|ui| list(ui, &m.kids, path, go, act)); }
            path.pop();
        }
    }
    let marks = std::mem::take(&mut t.info.marks);
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| list(ui, &marks, &mut vec![], &mut go, &mut act));
    t.info.marks = marks;
    match go { Some(Target::Page(p, y)) => { t.go(p, y.map(|y| (0., y))); } Some(Target::Uri(u)) => { shell::open_link(&u); } None => {} }
    match act { Some((path, Some(title))) => app.dlg = Some(crate::dialogs::Dlg::Rename { id: t.id, path, title }), Some((path, None)) => app.edit(t.id, "Delete bookmark", None, move |d| d.change_mark(&path, None)), None => {} }
}

fn load_notes(app: &App, id: u64, gen_: u64, from: usize) {
    app.job(move |e| { let d = e.doc(id)?; let to = (from + 12).min(d.count()); let mut v = vec![]; for p in from..to { v.extend(d.annots(p).unwrap_or_default().into_iter().map(|a| (p, a))); } Ok((v, to, d.count())) }, move |app, r: Res<(Vec<(usize, Annot)>, usize, usize)>| {
        let mut more = None;
        if let (Ok((v, to, n)), Some(t)) = (r, app.tab(id)) {
            if t.gen_ != gen_ { t.notes_busy = false; return; }
            if from == 0 || t.notes.as_ref().is_none_or(|x| x.0 != gen_) { t.notes = Some((gen_, vec![])); }
            t.notes.as_mut().unwrap().1.extend(v);
            if to < n { more = Some(to); } else { t.notes_busy = false; }
        }
        if let Some(f) = more { load_notes(app, id, gen_, f); }
    });
}
fn comments(app: &mut App, ui: &mut Ui, t: &mut Tab) {
    ui.label(theme::bold("Comments", 14.));
    if t.notes.as_ref().map(|n| n.0) != Some(t.gen_) && !t.notes_busy { t.notes_busy = true; load_notes(app, t.id, t.gen_, 0); }
    let Some((_, v)) = &t.notes else { return };
    if v.is_empty() { theme::dim(ui, if t.notes_busy { "Looking through the document…" } else { "No comments. Highlight text or add a note from the Comment tab." }); return; }
    let p = theme::pal(ui.ctx());
    let mut act = None;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let mut last = usize::MAX;
        for (pg, a) in v.iter().take(3000) {
            if *pg != last { last = *pg; ui.add_space(4.); theme::dim(ui, format!("Page {}", pg + 1)); }
            let (ico, name) = match a.kind { AK::Highlight => (icons::HIGHLIGHTER, "Highlight"), AK::Underline => (icons::UNDERLINE, "Underline"), AK::Strike => (icons::STRIKETHROUGH, "Strikethrough"), AK::Squiggly => (icons::SPLINE, "Squiggly"), AK::Note => (icons::STICKY_NOTE, "Note"), AK::Rect => (icons::SQUARE, "Rectangle"), AK::Oval => (icons::CIRCLE, "Oval"), AK::Ink => (icons::PEN_LINE, "Drawing"), AK::Text => (icons::TYPE, "Text box"), AK::Stamp => (icons::STAMP, "Stamp"), AK::Other => (icons::MESSAGE_SQUARE, "Comment") };
            let r = Frame::NONE.inner_margin(Margin::symmetric(6, 5)).show(ui, |ui| { ui.set_width(ui.available_width()); ui.horizontal_top(|ui| {
                ui.label(theme::icon(ico, 15.).color(p.accent));
                ui.vertical(|ui| { ui.add(Label::new(if a.text.is_empty() { name.to_string() } else { a.text.chars().take(160).collect() }).wrap()); if !a.author.is_empty() { ui.label(RichText::new(&a.author).small().color(p.dim)); } });
            }) }).response;
            let r = ui.interact(r.rect, ui.scope_id().with((pg, a.idx)), Sense::click());
            if r.hovered() { ui.painter().rect_filled(r.rect, 6., p.accent.gamma_multiply(0.08)); }
            if r.clicked() { act = Some((*pg, a.clone(), false)); }
            r.context_menu(|ui| if ui.button("Delete").clicked() { act = Some((*pg, a.clone(), true)); });
        }
    });
    if let Some((pg, a, del)) = act {
        if del { app.edit(t.id, "Delete comment", Some(pg), move |d| d.delete_annot(pg, a.idx)); }
        else { if t.mode == Mode::Pages { t.mode = Mode::Comment; } t.tool = Tool::Select; t.go(pg, Some((a.r.l, a.r.t))); t.picked = Some(Picked::Annot(pg, Box::new(a))); }
    }
}

fn search(app: &mut App, ui: &mut Ui, t: &mut Tab) {
    ui.label(theme::bold("Search", 14.));
    let r = ui.add(TextEdit::singleline(&mut t.find.q).hint_text("Find in document").desired_width(ui.available_width() - 6.).margin(Margin::symmetric(8, 6)));
    if std::mem::take(&mut app.focus_search) { r.request_focus(); }
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let mut again = r.changed();
    ui.horizontal(|ui| { again |= ui.checkbox(&mut t.find.case, "Match case").changed(); again |= ui.checkbox(&mut t.find.word, "Whole words").changed(); });
    // After an edit the old results no longer line up, so look again.
    if again || (t.find.ran != t.find.q && !t.find.q.is_empty()) { app.run_search(t); }
    else if enter { let back = ui.input(|i| i.modifiers.shift); app.next_hit(t, back); r.request_focus(); }
    if t.find.q.trim().is_empty() { return; }
    let total: usize = t.find.hits.values().map(Vec::len).sum();
    ui.horizontal(|ui| {
        theme::dim(ui, if !t.find.done { format!("{total} found, page {} of {}…", t.find.scanned, t.n()) } else if total == 0 { "No matches".into() } else { format!("{total} match{}", if total == 1 { "" } else { "es" }) });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| { if tool(ui, icons::CHEVRON_DOWN, "", false, total > 0, "Next (F3)").clicked() { app.next_hit(t, false); } if tool(ui, icons::CHEVRON_UP, "", false, total > 0, "Previous (Shift+F3)").clicked() { app.next_hit(t, true); } });
    });
    if t.find.done && total == 0 && t.data.values().all(|d| d.1.chars.is_empty()) { ui.label("These pages look like scans. Run Tools › Recognize text to make them searchable."); }
    let p = theme::pal(ui.ctx());
    let mut go = None;
    let rows: Vec<(usize, usize, &Hit)> = t.find.hits.iter().flat_map(|(p, h)| h.iter().enumerate().map(move |(i, h)| (*p, i, h))).collect();
    ScrollArea::vertical().auto_shrink(false).show_rows(ui, 40., rows.len(), |ui, range| for (pg, i, h) in &rows[range] {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 6., 40.), Sense::click());
        let cur = t.find.cur == Some((*pg, *i));
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, cur, format!("Page {}: {} {} {}", pg + 1, h.around.0, h.around.1, h.around.2)));
        if cur || resp.hovered() { ui.painter().rect_filled(r, 6., if cur { p.soft } else { p.hover }); }
        let mut j = text::LayoutJob::default();
        j.wrap = text::TextWrapping { max_width: r.width() - 40., max_rows: 2, ..Default::default() };
        let f = |c| TextFormat { font_id: FontId::proportional(12.), color: c, ..Default::default() };
        let tail: String = { let v: Vec<char> = h.around.0.chars().collect(); v[v.len().saturating_sub(14)..].iter().collect() };
        j.append(&format!("{tail} "), 0., f(p.dim));
        j.append(&h.around.1, 0., TextFormat { font_id: FontId::new(12., FontFamily::Name("bold".into())), color: p.text, ..Default::default() });
        j.append(&format!(" {}", h.around.2), 0., f(p.dim));
        let g = ui.painter().layout_job(j);
        ui.painter().galley(pos2(r.left() + 6., r.center().y - g.size().y / 2.), g, p.text);
        ui.painter().text(pos2(r.right() - 6., r.center().y), Align2::RIGHT_CENTER, format!("{}", pg + 1), FontId::proportional(12.), p.dim);
        if resp.clicked() { go = Some((*pg, *i)); }
    });
    if let Some(c) = go { t.find.cur = Some(c); if t.mode == Mode::Pages { t.mode = Mode::Read; t.tool = Tool::Select; } let id = t.id; let _ = app.tx.send(Box::new(move |a| a.show_hit(id))); }
}
