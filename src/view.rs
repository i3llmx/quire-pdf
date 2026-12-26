//! The page canvas: scrolling, zooming, painting, and every on-page tool.
use crate::app::App;
use crate::edit::Spec;
use crate::engine::*;
use crate::geom::{Geom, P, R};
use crate::tab::*;
use crate::textedit::{Item, Kind};
use crate::{icons, shell, theme};
use eframe::egui::{self, *};

fn to_scr(g: &Geom, pr: Rect, k: f32, p: P) -> Pos2 { let d = g.to_display(p); pr.min + vec2(d.0, d.1) * k }
fn rect_scr(g: &Geom, pr: Rect, k: f32, r: &R) -> Rect { Rect::from_two_pos(to_scr(g, pr, k, (r.l, r.b)), to_scr(g, pr, k, (r.r, r.t))) }
fn from_scr(g: &Geom, pr: Rect, k: f32, p: Pos2) -> P { let d = (p - pr.min) / k; g.to_page((d.x, d.y)) }
fn col(c: [u8; 4]) -> Color32 { Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]) }
fn handles(r: Rect) -> [Pos2; 8] { let c = r.center(); [r.left_top(), pos2(c.x, r.top()), r.right_top(), pos2(r.right(), c.y), r.right_bottom(), pos2(c.x, r.bottom()), r.left_bottom(), pos2(r.left(), c.y)] }
/// Resize a screen rectangle by dragging one of its handles.
fn resize(r: Rect, h: u8, d: Vec2, keep: bool) -> Rect {
    let (mut a, mut b) = (r.min, r.max);
    match h { 1 | 7 | 8 => a.x = (a.x + d.x).min(b.x - 6.), 3..=5 => b.x = (b.x + d.x).max(a.x + 6.), _ => {} }
    match h { 1..=3 => a.y = (a.y + d.y).min(b.y - 6.), 5..=7 => b.y = (b.y + d.y).max(a.y + 6.), _ => {} }
    if keep && h % 2 == 1 {
        let s = ((b.x - a.x) / r.width()).max((b.y - a.y) / r.height());
        let (w, hh) = (r.width() * s, r.height() * s);
        if matches!(h, 1 | 7) { a.x = b.x - w } else { b.x = a.x + w }
        if matches!(h, 1 | 3) { a.y = b.y - hh } else { b.y = a.y + hh }
    }
    Rect::from_min_max(a, b)
}
fn hit_annot(d: &PageData, p: P, tol: f32) -> Option<&Annot> {
    d.annots.iter().rev().find(|a| match a.kind {
        AK::Highlight | AK::Underline | AK::Strike | AK::Squiggly => a.quads.iter().any(|q| q.has(p)) || (a.quads.is_empty() && a.r.has(p)),
        AK::Ink => a.ink.iter().any(|l| l.windows(2).any(|w| seg(p, w[0], w[1]) < tol + a.width)),
        AK::Rect | AK::Oval if a.fill.is_none() => a.r.grow(tol).has(p) && !a.r.grow(-tol - a.width).has(p),
        AK::Other => a.r.has(p) && a.r.w() > 1.,
        _ => a.r.grow(tol).has(p),
    })
}
fn seg(p: P, a: P, b: P) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0., 1.);
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}
fn hit_item(it: &crate::textedit::Items, p: P) -> Option<&Item> {
    it.items.iter().filter(|i| i.r.grow(1.).has(p)).min_by(|a, b| {
        let k = |i: &Item| (!matches!(i.kind, Kind::Text(_)) as u8, i.r.w() * i.r.h());
        k(a).partial_cmp(&k(b)).unwrap_or(std::cmp::Ordering::Equal)
    })
}

pub fn show(app: &mut App, ui: &mut Ui, t: &mut Tab) {
    let ctx = ui.ctx().clone();
    let pal = theme::pal(&ctx);
    let view = ui.available_rect_before_wrap();
    let resp = ui.allocate_rect(view, Sense::click_and_drag());
    let painter = ui.painter_at(view);
    painter.rect_filled(view, 0., pal.canvas);
    let ppp = ctx.pixels_per_point();
    let resized = t.view.size() != view.size();
    t.view = view;
    if t.fit != Fit::Free || resized { t.refit(view.size()); }

    // Zoom about the pointer, scroll, keep the reading position.
    let (zoom, wheel, over) = (ui.input(|i| i.zoom_delta()), ui.input(|i| i.smooth_scroll_delta), resp.contains_pointer());
    let (mut rects, mut size) = t.layout(view.size());
    if over && zoom != 1. { let c = ui.input(|i| i.pointer.hover_pos()).unwrap_or(view.center()); zoom_to(t, t.zoom * zoom, Some(c)); (rects, size) = t.layout(view.size()); }
    if let Some((p, at)) = t.jump.take() {
        t.page = p;
        if t.flow == Flow::Single { (rects, size) = t.layout(view.size()); }
        t.scroll.y = rects[p].top() - 8.;
        if let (Some(at), Some(d)) = (at, t.page_data(p)) { let q = d.geom.turned(t.turn).to_display(at); t.scroll.y = rects[p].top() + q.1 * t.scale() - view.height() * 0.3; t.scroll.x = (rects[p].left() + q.0 * t.scale() - view.width() * 0.5).max(0.); }
    }
    if over && zoom == 1. && !matches!(t.drag, Drag::Move { .. }) {
        if t.flow == Flow::Single && wheel.y != 0. && ui.input(|i| i.raw_input_wheel()) {
            let (top, end) = (t.scroll.y <= 0.5, t.scroll.y >= size.y - view.height() - 0.5);
            if wheel.y > 0. && top && t.page > 0 && app.page_flip_ok(ui) { t.page -= 1; (rects, size) = t.layout(view.size()); t.scroll.y = f32::MAX; }
            else if wheel.y < 0. && end && t.page + 1 < t.n() && app.page_flip_ok(ui) { t.page += 1; (rects, size) = t.layout(view.size()); t.scroll.y = 0.; }
            else { t.scroll -= wheel; }
        } else { t.scroll -= wheel; }
    }
    // Scrollbars sit above the canvas so they win the pointer.
    let max = (size - view.size()).max(Vec2::ZERO);
    let mut bar_used = false;
    for ax in 0..2 {
        if max[ax] < 1. { continue; }
        let (len, vis) = (view.size()[ax] - 14., view.size()[ax] / size[ax]);
        let hl = (len * vis).max(36.);
        let pos = t.scroll[ax].clamp(0., max[ax]) / max[ax] * (len - hl);
        let track = if ax == 1 { Rect::from_min_size(pos2(view.right() - 13., view.top()), vec2(13., len)) } else { Rect::from_min_size(pos2(view.left(), view.bottom() - 13.), vec2(len, 13.)) };
        let r = ui.interact(track, resp.id.with(("bar", ax)), Sense::click_and_drag());
        if r.dragged() { t.scroll[ax] += r.drag_delta()[ax] * max[ax] / (len - hl).max(1.); }
        else if r.clicked() { if let Some(p) = r.interact_pointer_pos() { t.scroll[ax] = ((p - track.min)[ax] - hl / 2.) / (len - hl).max(1.) * max[ax]; } }
        let hot = r.hovered() || r.dragged();
        bar_used |= hot;
        let w = if hot { 9. } else { 6. };
        let thumb = if ax == 1 { Rect::from_min_size(pos2(track.right() - w - 2., track.top() + pos + 2.), vec2(w, hl)) } else { Rect::from_min_size(pos2(track.left() + pos + 2., track.bottom() - w - 2.), vec2(hl, w)) };
        ctx.layer_painter(resp.layer_id).with_clip_rect(view).rect_filled(thumb, w / 2., pal.dim.gamma_multiply(if hot { 0.8 } else { 0.45 }));
    }
    t.scroll = vec2(t.scroll.x.clamp(0., max.x), t.scroll.y.clamp(0., max.y));
    if max.x > 0. && t.fit != Fit::Free { t.scroll.x = max.x / 2.; }

    let k = t.scale();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let on_screen: Vec<(usize, Rect)> = rects.iter().enumerate().filter(|(_, r)| r.is_positive()).map(|(i, r)| (i, r.translate(view.min.to_vec2() - t.scroll)))
        .skip_while(|(_, r)| r.bottom() < view.top()).take_while(|(_, r)| r.top() < view.bottom()).filter(|(_, r)| r.intersects(view))
        .map(|(i, r)| { let full = [(r.width() * ppp).round().max(1.), (r.height() * ppp).round().max(1.)]; (i, Rect::from_min_size(pos2(snap(r.left()), snap(r.top())), vec2(full[0] / ppp, full[1] / ppp))) }).collect();
    if t.flow != Flow::Single { if let Some((i, _)) = on_screen.iter().max_by(|a, b| a.1.intersect(view).area().total_cmp(&b.1.intersect(view).area()).then(b.0.cmp(&a.0))) { t.page = *i; } }

    // Paint pages and collect what still needs rendering.
    let mut wants: Vec<Want> = vec![];
    let paper = if app.set.night { Color32::from_rgb(22, 22, 22) } else { Color32::WHITE };
    for (i, r) in &on_screen {
        painter.rect_filled(r.translate(vec2(0., 1.5)).expand(1.), 1., Color32::from_black_alpha(36));
        painter.rect_filled(*r, 0., paper);
        let w = want_for(t, *i, *r, view, ppp, app.set.night);
        if let Some(x) = t.tex.get(i) {
            if let Some(tx) = &x.tex {
                let f = vec2(r.width() / x.want.full[0] as f32, r.height() / x.want.full[1] as f32);
                if x.want.turn == t.turn {
                    if x.want.clip[2] != x.want.full[0] || x.want.clip[3] != x.want.full[1] { thumb_under(t, *i, *r, &painter); }
                    let c = x.want.clip;
                    painter.image(tx.id(), Rect::from_min_size(r.min + vec2(c[0] as f32 * f.x, c[1] as f32 * f.y), vec2(c[2] as f32 * f.x, c[3] as f32 * f.y)), Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)), Color32::WHITE);
                }
            } else { painter.text(r.center(), Align2::CENTER_CENTER, "This page is damaged and can't be shown.", FontId::proportional(14.), pal.dim); }
        } else { thumb_under(t, *i, *r, &painter); }
        if t.tex.get(i).is_none_or(|x| !covers(&x.want, &w)) { wants.push(w); }
        app.ask(t, *i, false);
        if t.tool == Tool::Object { app.ask(t, *i, true); }
    }
    app.wants.extend(wants);
    // Read ahead one screen in each direction, at low priority.
    if let (Some(a), Some(b)) = (on_screen.first(), on_screen.last()) {
        for j in [Some(b.0 + 1), a.0.checked_sub(1)].into_iter().flatten().filter(|j| *j < rects.len()) {
            let s = t.size(j) * k;
            let w = want_for(t, j, Rect::from_min_size(view.min, vec2((s.x * ppp).round() / ppp, (s.y * ppp).round() / ppp)), view, ppp, app.set.night);
            if w.clip[2] == w.full[0] && t.tex.get(&j).is_none_or(|x| x.want != w) { app.later.push(w); }
            app.ask(t, j, false);
        }
        let (lo, hi) = (a.0.saturating_sub(4), b.0 + 4);
        t.tex.retain(|p, _| *p >= lo && *p <= hi);
        if t.data.len() > 60 { t.data.retain(|p, _| *p + 25 >= lo && *p <= hi + 25); t.asked.retain(|a| a.0 + 25 >= lo && a.0 <= hi + 25); }
    }

    // Overlays
    for (i, r) in &on_screen {
        let Some(d) = t.page_data(*i) else { continue };
        let g = d.geom.turned(t.turn);
        let rs = |q: &R| rect_scr(&g, *r, k, q);
        if let Some(h) = t.find.hits.get(i) {
            for (n, h) in h.iter().enumerate() {
                let cur = t.find.cur == Some((*i, n));
                for q in line_rects(&d, h.at, h.at + h.len) { let q = rs(&q); painter.rect_filled(q, 2., if cur { Color32::from_rgba_unmultiplied(255, 120, 30, 120) } else { Color32::from_rgba_unmultiplied(255, 210, 40, 95) }); if cur { painter.rect_stroke(q.expand(1.), 2., Stroke::new(1.5, Color32::from_rgb(230, 90, 10)), StrokeKind::Outside); } }
            }
        }
        for q in t.sel_rects(*i) { painter.rect_filled(rs(&q), 1., pal.accent.gamma_multiply(0.30)); }
        for (n, (_, q)) in t.marks.iter().enumerate().filter(|m| m.1.0 == *i) {
            let q = rs(q);
            painter.rect(q, 0., Color32::from_rgba_unmultiplied(20, 20, 20, 90), Stroke::new(1.5, Color32::from_rgb(200, 40, 30)), StrokeKind::Inside);
            let _ = n;
        }
        if t.mode == Mode::Forms { for w in &d.widgets { painter.rect_stroke(rs(&w.r), 2., Stroke::new(1., pal.accent.gamma_multiply(0.7)), StrokeKind::Outside); } }
    }
    if let Some((p, r)) = t.repick.filter(|_| t.armed) {
        if let Some(d) = t.page_data(p).filter(|_| t.data[&p].0 == t.revs[p]) {
            if t.tool != Tool::Object {
                t.repick = None;
                t.picked = d.annots.iter().rev().find(|a| (a.r.l - r.l).abs() + (a.r.b - r.b).abs() < 16.).map(|a| Picked::Annot(p, Box::new(a.clone())));
            } else if let Some((v, it)) = t.items.get(&p) { if *v == t.revs[p] { t.repick = None; t.picked = it.items.iter().min_by(|a, b| { let f = |i: &Item| (i.r.l - r.l).abs() + (i.r.t - r.t).abs() + (i.r.r - r.r).abs(); f(a).total_cmp(&f(b)) }).map(|i| Picked::Item(p, i.clone())); } }
        }
    }

    let ptr = ui.input(|i| i.pointer.hover_pos());
    let find_page = |p: Pos2| on_screen.iter().find(|(_, r)| r.contains(p)).or(on_screen.iter().min_by(|a, b| a.1.distance_to_pos(p).total_cmp(&b.1.distance_to_pos(p)))).copied();
    let locate = |t: &Tab, p: Pos2| -> Option<(usize, Rect, Geom, P)> { let (i, r) = find_page(p)?; let g = t.page_data(i)?.geom.turned(t.turn); Some((i, r, g, from_scr(&g, r, k, p))) };

    // Selection frame and its handles
    let mut handle_at: Option<u8> = None;
    if let Some(pk) = &t.picked {
        if let (Some((_, r)), Some(d)) = (on_screen.iter().find(|(i, _)| *i == pk.page()), t.page_data(pk.page())) {
            let g = d.geom.turned(t.turn);
            let now = if let Drag::Move { now, .. } = &t.drag { *now } else { pk.rect() };
            let s = rect_scr(&g, *r, k, &now).expand(2.);
            painter.rect_stroke(s, 1., Stroke::new(1.5, pal.accent), StrokeKind::Outside);
            let sizable = match pk { Picked::Annot(_, a) => matches!(a.kind, AK::Rect | AK::Oval | AK::Ink | AK::Text | AK::Stamp), Picked::Item(_, i) => !matches!(i.kind, Kind::Text(_)) };
            let movable = !matches!(pk, Picked::Annot(_, a) if matches!(a.kind, AK::Highlight | AK::Underline | AK::Strike | AK::Squiggly | AK::Other));
            if movable && ptr.is_some_and(|p| s.expand(3.).contains(p)) { handle_at = Some(0); }
            if sizable { for (n, h) in handles(s).into_iter().enumerate() {
                painter.rect(Rect::from_center_size(h, vec2(8., 8.)), 2., Color32::WHITE, Stroke::new(1.5, pal.accent), StrokeKind::Inside);
                if ptr.is_some_and(|p| p.distance(h) < 9.) { handle_at = Some(n as u8 + 1); }
            } }
        }
    }

    // ---- input ----
    let press = ui.input(|i| i.pointer.press_origin());
    let shift = ui.input(|i| i.modifiers.shift);
    let editing_rect = t.editing.as_ref().and_then(|e| { let (_, r) = on_screen.iter().find(|(i, _)| *i == e.page)?; let g = t.page_data(e.page)?.geom.turned(t.turn); Some(rect_scr(&g, *r, k, &e.r)) });
    if t.editing.is_some() && ui.input(|i| i.pointer.primary_pressed()) && over && !bar_used && !editing_rect.is_some_and(|r| ptr.is_some_and(|p| r.expand(6.).contains(p))) { commit(app, t); }
    let hover = ptr.filter(|_| over && !bar_used).and_then(|p| locate(t, p).filter(|l| l.1.contains(p)));
    let can_mark = t.info.can(PERM_ANNOT) || t.info.can(PERM_MODIFY);
    let mut cursor = match &t.tool {
        Tool::Hand => if matches!(t.drag, Drag::Pan) { CursorIcon::Grabbing } else { CursorIcon::Grab },
        Tool::Select | Tool::Object => CursorIcon::Default, x if x.marks_text().is_some() => CursorIcon::Text, Tool::AddText | Tool::TextBox => CursorIcon::Text, _ => CursorIcon::Crosshair,
    };
    let mut hover_item: Option<(Rect, bool)> = None;
    if let Some((i, r, g, p)) = hover {
        let d = t.page_data(i).unwrap();
        if t.tool == Tool::Select {
            if let Some(w) = d.widgets.iter().find(|w| w.r.has(p) && !w.readonly && w.kind != WK::Sign) { cursor = if w.kind == WK::Text { CursorIcon::Text } else { CursorIcon::PointingHand }; }
            else if hit_annot(&d, p, 3.).is_some() { cursor = CursorIcon::PointingHand; }
            else if d.links.iter().any(|l| l.r.has(p)) { cursor = CursorIcon::PointingHand; }
            else if d.chars.iter().any(|c| !c.gen_ && c.r.grow(1.5).has(p)) { cursor = CursorIcon::Text; }
        }
        if t.tool == Tool::Object && matches!(t.drag, Drag::None) {
            if let Some((_, it)) = t.items.get(&i) { if let Some(x) = hit_item(it, p) { hover_item = Some((rect_scr(&g, r, k, &x.r), matches!(x.kind, Kind::Text(_)))); cursor = CursorIcon::PointingHand; } }
        }
    }
    if let Some((r, text)) = hover_item { painter.rect_stroke(r.expand(2.), 2., Stroke::new(1., if text { pal.accent } else { Color32::from_rgb(200, 120, 30) }), StrokeKind::Outside); }
    if let Some(h) = handle_at { cursor = match h { 0 => CursorIcon::Move, 1 | 5 => CursorIcon::ResizeNwSe, 3 | 7 => CursorIcon::ResizeNeSw, 2 | 6 => CursorIcon::ResizeVertical, _ => CursorIcon::ResizeHorizontal }; }
    if over && !bar_used { ctx.set_cursor_icon(cursor); }

    // Middle button always pans
    if resp.dragged_by(PointerButton::Middle) { t.scroll -= resp.drag_delta(); }
    if resp.drag_started_by(PointerButton::Primary) && !bar_used {
        if let Some((i, r, g, p)) = press.and_then(|p| locate(t, p)) {
            let d = t.page_data(i).unwrap();
            t.drag = if let (Some(h), Some(pk)) = (handle_at, &t.picked) { Drag::Move { page: i, handle: h, from: pk.rect(), start: p, now: pk.rect() } } else {
                match &t.tool {
                    Tool::Hand => Drag::Pan,
                    Tool::Select => {
                        if let Some(a) = hit_annot(&d, p, 3.).filter(|a| !matches!(a.kind, AK::Highlight | AK::Underline | AK::Strike | AK::Squiggly | AK::Other)) {
                            t.picked = Some(Picked::Annot(i, Box::new(a.clone())));
                            Drag::Move { page: i, handle: 0, from: a.r, start: p, now: a.r }
                        } else { begin_text(t, i, &g, p); Drag::Text }
                    }
                    x if x.marks_text().is_some() => { begin_text(t, i, &g, p); Drag::Text }
                    Tool::Object => match t.items.get(&i).and_then(|it| hit_item(&it.1, p)).cloned() {
                        Some(x) => { let r0 = x.r; t.picked = Some(Picked::Item(i, x)); Drag::Move { page: i, handle: 0, from: r0, start: p, now: r0 } }
                        None => Drag::Pan,
                    },
                    Tool::Pen => Drag::Ink(i, vec![p]),
                    Tool::Eraser => Drag::Erase(i),
                    Tool::Note => Drag::None,
                    _ => Drag::Shape(i, p, p),
                }
            };
            let _ = r;
        }
    }
    if resp.dragged_by(PointerButton::Primary) {
        if let Some(q) = ptr.or(resp.interact_pointer_pos()) {
            let fixed = |t: &Tab, i: usize| on_screen.iter().find(|(j, _)| *j == i).and_then(|(_, r)| Some((*r, t.page_data(i)?.geom.turned(t.turn))));
            let mut drag = std::mem::replace(&mut t.drag, Drag::None);
            match &mut drag {
                Drag::Pan => t.scroll -= resp.drag_delta(),
                Drag::Text => {
                    if let Some((i, _, g, p)) = locate(t, q) { if let (Some(d), Some(s)) = (t.page_data(i), &mut t.sel) { let dd = PageData { geom: g, ..Default::default() }; let _ = dd; if let Some(c) = caret_in(&d, &g, p) { s.b = (i, c); } } }
                    let edge = if q.y < view.top() + 24. { -12. } else if q.y > view.bottom() - 24. { 12. } else { 0. };
                    if edge != 0. { t.scroll.y += edge; ctx.request_repaint(); }
                }
                Drag::Shape(i, a, b) => if let Some((r, g)) = fixed(t, *i) {
                    let mut e = r.clamp(q);
                    if shift { let s = to_scr(&g, r, k, *a); let v = e - s; e = if matches!(t.tool, Tool::Line | Tool::Arrow) { let an = (v.y.atan2(v.x) / 0.7853982).round() * 0.7853982; s + Vec2::angled(an) * v.length() } else { let m = v.x.abs().max(v.y.abs()); s + vec2(m * v.x.signum(), m * v.y.signum()) }; }
                    *b = from_scr(&g, r, k, e);
                },
                Drag::Ink(i, v) => if let Some((r, g)) = fixed(t, *i) { let p = from_scr(&g, r, k, r.clamp(q)); if v.last().is_none_or(|l| (l.0 - p.0).hypot(l.1 - p.1) > 0.7 / k) { v.push(p); } },
                Drag::Erase(i) => if let Some((r, g)) = fixed(t, *i) {
                    let p = from_scr(&g, r, k, q);
                    let d = t.page_data(*i).unwrap();
                    let gone = d.annots.iter().find(|a| a.kind == AK::Ink && a.ink.iter().any(|l| l.windows(2).any(|w| seg(p, w[0], w[1]) < 6. / k + a.width))).map(|a| a.idx);
                    if let (Some(x), true) = (gone, t.data[i].0 == t.revs[*i]) { let i = *i; t.revs[i] += 1; app.edit(t.id, "Erase", Some(i), move |d| d.delete_annot(i, x)); }
                    painter.circle_stroke(q, 6., Stroke::new(1.5, pal.dim));
                },
                Drag::Move { page, handle, from, start, now } => if let Some((r, g)) = fixed(t, *page) {
                    let s0 = rect_scr(&g, r, k, from);
                    let dv = q - to_scr(&g, r, k, *start);
                    let keep = match &t.picked { Some(Picked::Item(_, i)) => i.kind == Kind::Image, Some(Picked::Annot(_, a)) => a.kind == AK::Stamp, _ => false } != shift;
                    let s1 = if *handle == 0 { s0.translate(dv) } else { resize(s0, *handle, dv, keep) };
                    *now = R::new(from_scr(&g, r, k, s1.min), from_scr(&g, r, k, s1.max));
                },
                Drag::None => {}
            }
            t.drag = drag;
        }
    }
    // Live preview of what's being drawn
    let preview = |i: usize| on_screen.iter().find(|(j, _)| *j == i).and_then(|(_, r)| Some((*r, t.page_data(i)?.geom.turned(t.turn))));
    match &t.drag {
        Drag::Shape(i, a, b) => if let Some((r, g)) = preview(*i) {
            let (sa, sb) = (to_scr(&g, r, k, *a), to_scr(&g, r, k, *b));
            let q = Rect::from_two_pos(sa, sb);
            let st = Stroke::new((app.set.width * k).max(1.), col(app.set.ink));
            match t.tool {
                Tool::Rect => { painter.rect_stroke(q, 0., st, StrokeKind::Middle); }
                Tool::Oval => { painter.add(epaint::EllipseShape { center: q.center(), radius: q.size() / 2., fill: Color32::TRANSPARENT, stroke: st, angle: 0. }); }
                Tool::Line | Tool::Arrow => { for l in line_strokes(*a, *b, t.tool == Tool::Arrow, app.set.width) { painter.line(l.iter().map(|p| to_scr(&g, r, k, *p)).collect(), st); } }
                Tool::Redact => { painter.rect(q, 0., Color32::from_black_alpha(90), Stroke::new(1.5, Color32::from_rgb(200, 40, 30)), StrokeKind::Inside); }
                Tool::Crop => { for s in [Rect::from_min_max(r.min, pos2(r.right(), q.top())), Rect::from_min_max(pos2(r.left(), q.bottom()), r.max), Rect::from_min_max(pos2(r.left(), q.top()), q.left_bottom()), Rect::from_min_max(q.right_top(), pos2(r.right(), q.bottom()))] { painter.rect_filled(s, 0., Color32::from_black_alpha(110)); } painter.rect_stroke(q, 0., Stroke::new(1.5, pal.accent), StrokeKind::Outside); }
                _ => { painter.rect(q, 2., pal.accent.gamma_multiply(0.12), Stroke::new(1.5, pal.accent), StrokeKind::Inside); }
            }
        },
        Drag::Ink(i, v) => if let Some((r, g)) = preview(*i) { painter.line(v.iter().map(|p| to_scr(&g, r, k, *p)).collect(), Stroke::new((app.set.width * k).max(1.), col(app.set.ink))); },
        _ => {}
    }
    if resp.drag_stopped() { finish_drag(app, t, can_mark, k); }

    if resp.clicked() && !bar_used {
        if let Some((i, r, g, p)) = hover { click(app, ui, t, i, r, g, p, resp.double_clicked(), can_mark, k); } else { t.sel = None; t.picked = None; }
    }
    if resp.double_clicked() && t.tool == Tool::Select && t.editing.is_none() {
        if let Some((i, _, g, p)) = hover { if let Some(d) = t.page_data(i) { if let Some(c) = caret_in(&d, &g, p) { word_at(t, &d, i, c, ui.input(|x| x.pointer.button_triple_clicked(PointerButton::Primary))); } } }
    }
    if resp.triple_clicked() && t.tool == Tool::Select && t.editing.is_none() {
        if let Some((i, _, g, p)) = hover { if let Some(d) = t.page_data(i) { if let Some(c) = caret_in(&d, &g, p) { word_at(t, &d, i, c, true); } } }
    }
    if let Some((i, _, _, p)) = hover {
        if t.tool == Tool::Select && matches!(t.drag, Drag::None) && t.editing.is_none() {
            let d = t.page_data(i).unwrap();
            if let Some(l) = d.links.iter().find(|l| l.r.has(p)) { let tip = match &l.to { Target::Uri(u) => u.clone(), Target::Page(p, _) => format!("Go to page {}", p + 1) }; resp.clone().on_hover_text_at_pointer(tip); }
            else if let Some(a) = hit_annot(&d, p, 3.).filter(|a| !a.text.is_empty() && a.kind != AK::Text) { resp.clone().on_hover_text_at_pointer(if a.author.is_empty() { a.text.clone() } else { format!("{}\n{}", a.author, a.text) }); }
        }
    }
    context_menu(app, t, &resp, hover.map(|h| (h.0, h.3)), can_mark);
    if let Some(r) = editing_rect { editor(app, ui, t, r, k); }
    selection_bar(app, ui, t, &on_screen, k, can_mark);
}

trait Wheel { fn raw_input_wheel(&self) -> bool; }
impl Wheel for InputState { fn raw_input_wheel(&self) -> bool { self.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. })) } }

fn caret_in(d: &PageData, g: &Geom, p: P) -> Option<usize> {
    if *g == d.geom { return caret(d, g.to_display(p)); }
    let t = PageData { geom: *g, chars: d.chars.clone(), ..Default::default() };
    caret(&t, g.to_display(p))
}
fn begin_text(t: &mut Tab, i: usize, g: &Geom, p: P) {
    t.picked = None;
    t.sel = t.page_data(i).and_then(|d| caret_in(&d, g, p)).map(|c| Sel { a: (i, c), b: (i, c) });
}
fn word_at(t: &mut Tab, d: &PageData, i: usize, c: usize, line: bool) {
    let stop = |c: char| if line { matches!(c, '\r' | '\n') } else { !(c.is_alphanumeric() || matches!(c, '\'' | '’' | '_')) };
    let n = d.chars.len();
    if n == 0 { return; }
    let c = c.min(n - 1);
    let c = if c > 0 && stop(d.chars[c].c) { c - 1 } else { c };
    let (mut a, mut b) = (c, c);
    while a > 0 && !stop(d.chars[a - 1].c) { a -= 1; }
    while b < n && !stop(d.chars[b].c) { b += 1; }
    if b > a { t.sel = Some(Sel { a: (i, a), b: (i, b) }); }
}
fn thumb_under(t: &Tab, i: usize, r: Rect, p: &Painter) {
    if let Some(Tex { tex: Some(x), want }) = t.thumbs.get(&i) { if want.turn == t.turn { p.image(x.id(), r, Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)), Color32::WHITE); } }
}
fn want_for(t: &Tab, i: usize, r: Rect, view: Rect, ppp: f32, night: bool) -> Want {
    let full = [(r.width() * ppp).round() as i32, (r.height() * ppp).round() as i32];
    let clip = if full[0] as i64 * full[1] as i64 <= 14_000_000 && full[0] < 8000 && full[1] < 8000 { [0, 0, full[0], full[1]] } else {
        // Deep zoom: only the visible part, snapped to a grid so small scrolls reuse it.
        let v = view.intersect(r);
        let f = |a: f32, step: i32, up: bool| { let x = (a * ppp) as i32; if up { (x + step).div_euclid(step) * step + step } else { x.div_euclid(step) * step - step } };
        let (x0, y0) = (f(v.left() - r.left(), 512, false).max(0), f(v.top() - r.top(), 512, false).max(0));
        let (x1, y1) = (f(v.right() - r.left(), 512, true).min(full[0]), f(v.bottom() - r.top(), 512, true).min(full[1]));
        [x0, y0, (x1 - x0).max(1), (y1 - y0).max(1)]
    };
    Want { doc: t.id, page: i, rev: t.revs[i], full, clip, turn: t.turn, night, thumb: false }
}
fn covers(have: &Want, w: &Want) -> bool {
    have.rev == w.rev && have.full == w.full && have.turn == w.turn && have.night == w.night
        && have.clip[0] <= w.clip[0] && have.clip[1] <= w.clip[1] && have.clip[0] + have.clip[2] >= w.clip[0] + w.clip[2] && have.clip[1] + have.clip[3] >= w.clip[1] + w.clip[3]
}
pub fn zoom_to(t: &mut Tab, z: f32, about: Option<Pos2>) {
    let c = about.unwrap_or(t.view.center());
    let (old, _) = t.layout(t.view.size());
    let at = c - t.view.min + t.scroll;
    let i = old.iter().enumerate().filter(|r| r.1.is_positive()).min_by(|a, b| a.1.distance_to_pos(at.to_pos2()).total_cmp(&b.1.distance_to_pos(at.to_pos2()))).map_or(0, |r| r.0);
    let f = (at.to_pos2() - old[i].min) / old[i].size();
    t.fit = Fit::Free;
    t.zoom = z.clamp(0.08, 64.);
    let (new, _) = t.layout(t.view.size());
    t.scroll = new[i].min.to_vec2() + f * new[i].size() - (c - t.view.min);
}
pub fn line_strokes(a: P, b: P, arrow: bool, w: f32) -> Vec<Vec<P>> {
    let mut v = vec![vec![a, b]];
    if arrow {
        let l = (b.0 - a.0).hypot(b.1 - a.1).max(0.01);
        let s = (6. + w * 3.).min(l * 0.6);
        let (ux, uy) = ((b.0 - a.0) / l, (b.1 - a.1) / l);
        let h = |k: f32| (b.0 - s * ux - k * s * 0.5 * uy, b.1 - s * uy + k * s * 0.5 * ux);
        v.push(vec![h(1.), b, h(-1.)]);
    }
    v
}

fn finish_drag(app: &mut App, t: &mut Tab, can_mark: bool, k: f32) {
    let id = t.id;
    match std::mem::replace(&mut t.drag, Drag::None) {
        Drag::Text => if let Some(kind) = t.tool.marks_text() { mark_selection(app, t, kind); },
        Drag::Ink(i, v) => {
            if v.len() < 2 { return; }
            let mut s = spec_from(AK::Ink, R::default(), app.set.ink, app.set.width, &app.set.author);
            s.ink = vec![smooth(&v)];
            app.edit(id, "Drawing", Some(i), move |d| d.add_annot(i, &s));
        }
        Drag::Shape(i, a, b) => {
            let r = R::new(a, b);
            if r.w().max(r.h()) * k < 5. { return; }
            let mut s = spec_from(AK::Rect, r, app.set.ink, app.set.width, &app.set.author);
            s.fill = app.set.fill;
            match t.tool.clone() {
                Tool::Rect | Tool::Oval | Tool::Line | Tool::Arrow => {
                    let label = match t.tool { Tool::Rect => "Rectangle", Tool::Oval => { s.kind = AK::Oval; "Oval" } _ => { s.kind = AK::Ink; s.fill = None; s.ink = line_strokes(a, b, t.tool == Tool::Arrow, s.width); "Line" } };
                    t.repick = Some((i, r));
                    app.edit(id, label, Some(i), move |d| d.add_annot(i, &s));
                }
                Tool::TextBox | Tool::AddText => start_text(app, t, i, r),
                Tool::AddImage => if let Some(p) = t.picture.take() {
                    let (w, h) = fit_in(r.w(), r.h(), p.w as f32 / p.h as f32);
                    let c = r.center();
                    let r = R { l: c.0 - w / 2., r: c.0 + w / 2., b: c.1 - h / 2., t: c.1 + h / 2. };
                    place_image(app, t, i, r, p);
                },
                Tool::Redact => { t.marks.push((i, r)); }
                Tool::Crop => app.dialog_crop(t, i, r),
                Tool::Link => app.dialog_link(id, i, r),
                Tool::Field(n) => app.dialog_field(id, i, r, n),
                Tool::Stamp(x) => { s.kind = AK::Stamp; s.fill = None; s.text = x; t.repick = Some((i, r)); app.edit(id, "Stamp", Some(i), move |d| d.add_annot(i, &s)); }
                Tool::Sign(n) => app.place_signature(t, i, r, n),
                _ => {}
            }
        }
        Drag::Move { page, from, now, .. } => {
            if (now.l - from.l).abs() + (now.b - from.b).abs() + (now.r - from.r).abs() + (now.t - from.t).abs() < 0.3 { return; }
            match t.picked.clone() {
                Some(Picked::Annot(_, a)) if can_mark => { t.repick = Some((page, now)); app.edit(id, "Move comment", Some(page), move |d| d.move_annot(page, &a, now)); }
                Some(Picked::Item(_, x)) => { t.repick = Some((page, now)); app.edit(id, "Move", Some(page), move |d| d.move_items(page, &x.objs, from, now)); }
                _ => {}
            }
        }
        _ => {}
    }
}
fn fit_in(w: f32, h: f32, ratio: f32) -> (f32, f32) { if w / h > ratio { (h * ratio, h) } else { (w, w / ratio) } }
fn place_image(app: &mut App, t: &mut Tab, i: usize, r: R, p: crate::edit::Picture) {
    t.tool = Tool::Object;
    t.repick = Some((i, r));
    app.edit(t.id, "Add image", Some(i), move |d| d.add_image(i, r, &p));
}
/// Light smoothing so mouse-drawn ink isn't jagged.
fn smooth(v: &[P]) -> Vec<P> {
    if v.len() < 4 { return v.to_vec(); }
    let mut o = vec![v[0]];
    for w in v.windows(3) { o.push(((w[0].0 + 2. * w[1].0 + w[2].0) / 4., (w[0].1 + 2. * w[1].1 + w[2].1) / 4.)); }
    o.push(*v.last().unwrap());
    o
}
pub fn mark_selection(app: &mut App, t: &mut Tab, kind: AK) {
    let Some(s) = t.sel.take() else { return };
    let text = { t.sel = Some(s); let x = t.selected_text(); x };
    let (a, b) = s.ordered();
    let color = match kind { AK::Highlight => app.set.hilite, AK::Strike => [214, 48, 49, 255], _ => app.set.ink };
    let parts: Vec<(usize, Spec)> = (a.0..=b.0).filter_map(|p| {
        let q = t.sel_rects(p);
        if q.is_empty() { return None; }
        let mut s = spec_from(kind, q[0], color, 1., &app.set.author);
        s.quads = q;
        s.text = if a.0 == b.0 { text.clone() } else { String::new() };
        Some((p, s))
    }).collect();
    t.sel = None;
    if parts.is_empty() { return; }
    let label = match kind { AK::Highlight => "Highlight", AK::Underline => "Underline", AK::Strike => "Strikethrough", _ => "Squiggly" };
    app.edit(t.id, label, if parts.len() == 1 { Some(parts[0].0) } else { None }, move |d| { for (p, s) in &parts { d.add_annot(*p, s)?; } Ok(()) });
}

fn click(app: &mut App, ui: &Ui, t: &mut Tab, i: usize, r: Rect, g: Geom, p: P, double: bool, can_mark: bool, k: f32) {
    let d = t.page_data(i).unwrap();
    let id = t.id;
    // An upright rectangle of the given size on this page, top-left at the click.
    let sized = |w: f32, h: f32| { let q = g.to_display(p); g.rect_to_page(q, (q.0 + w, q.1 + h)) };
    match t.tool.clone() {
        Tool::Select | Tool::Hand => {
            t.sel = None;
            if t.tool == Tool::Select {
                if let Some(w) = d.widgets.iter().rev().find(|w| w.r.has(p) && w.kind != WK::Sign) { field_click(app, t, i, w.clone()); return; }
                if let Some(a) = hit_annot(&d, p, 3.) {
                    if double && can_mark { open_annot(t, i, a); } else { t.picked = Some(Picked::Annot(i, Box::new(a.clone()))); }
                    return;
                }
            }
            t.picked = None;
            if let Some(l) = d.links.iter().find(|l| l.r.has(p)) {
                match &l.to { Target::Page(n, y) => t.go(*n, y.map(|y| (0., y))), Target::Uri(u) => if !shell::open_link(u) { app.toast(format!("Blocked a link that isn't a web or mail address: {u}")); } }
            }
        }
        Tool::Object => {
            let hit = t.items.get(&i).and_then(|it| hit_item(&it.1, p).cloned());
            let again = match (&hit, &t.picked) { (Some(h), Some(Picked::Item(q, x))) => *q == i && h.objs == x.objs, _ => false };
            match hit {
                Some(h) if (double || again) && matches!(h.kind, Kind::Text(_)) => edit_block(t, i, &h),
                Some(h) => t.picked = Some(Picked::Item(i, h)),
                None => t.picked = None,
            }
        }
        Tool::Note => { let q = sized(20., 20.); t.editing = Some(Editing { page: i, kind: EditKind::Note(None), text: String::new(), style: Default::default(), orig: Default::default(), r: q, focus: true }); }
        Tool::TextBox | Tool::AddText => { let w = (r.right() - to_scr(&g, r, k, p).x) / k; start_text(app, t, i, sized(w.clamp(60., 240.), app.set.text.size * 1.5)); }
        Tool::Stamp(x) => { let w = 40. + x.len() as f32 * 11.; let q = sized(w, 40.).offset(center_shift(&g, w, 40.)); let mut s = spec_from(AK::Stamp, q, stamp_color(&x), 2., &app.set.author); s.text = x; t.repick = Some((i, q)); app.edit(id, "Stamp", Some(i), move |d| d.add_annot(i, &s)); }
        Tool::Sign(n) => { let q = sized(170., 60.).offset(center_shift(&g, 170., 60.)); app.place_signature(t, i, q, n); }
        Tool::AddImage => if let Some(pic) = t.picture.take() { let s = g.size(); let (w, h) = fit_in((pic.w as f32 * 0.75).min(s.0 * 0.5), (pic.h as f32 * 0.75).min(s.1 * 0.5), pic.w as f32 / pic.h as f32); place_image(app, t, i, sized(w, h), pic); },
        Tool::Eraser => if let Some(a) = hit_annot(&d, p, 5.) { let x = a.idx; app.edit(id, "Erase", Some(i), move |d| d.delete_annot(i, x)); },
        Tool::Redact => if let Some(n) = t.marks.iter().rposition(|m| m.0 == i && m.1.has(p)) { t.marks.remove(n); },
        Tool::Field(n) => { let q = if n == 2 { sized(16., 16.) } else { sized(180., 22.) }; app.dialog_field(id, i, q, n); }
        _ => {}
    }
    let _ = ui;
}
fn center_shift(g: &Geom, w: f32, h: f32) -> P { let (o, q) = (g.to_page((0., 0.)), g.to_page((-w / 2., -h / 2.))); (q.0 - o.0, q.1 - o.1) }
pub fn stamp_color(s: &str) -> [u8; 4] { match s { "APPROVED" | "FINAL" | "PAID" => [22, 128, 61, 255], "DRAFT" | "FOR REVIEW" | "COPY" => [29, 78, 176, 255], _ => [190, 30, 45, 255] } }
fn open_annot(t: &mut Tab, i: usize, a: &Annot) {
    let s = Spec::of(a);
    let kind = if a.kind == AK::Text { EditKind::BoxText(Box::new(a.clone())) } else { EditKind::Note(Some(a.idx)) };
    t.picked = None;
    t.editing = Some(Editing { page: i, kind, text: a.text.clone(), style: s.style.clone(), orig: s.style, r: a.r, focus: true });
}
pub fn edit_block(t: &mut Tab, i: usize, h: &Item) {
    let (Kind::Text(n), Some((_, it))) = (&h.kind, t.items.get(&i)) else { return };
    let b = it.blocks[*n].clone();
    t.picked = None;
    t.editing = Some(Editing { page: i, kind: EditKind::Block { idx: *n, old: b.text.clone() }, text: b.text, orig: b.style.clone(), style: b.style, r: b.r, focus: true });
}
fn start_text(app: &App, t: &mut Tab, i: usize, r: R) {
    let kind = if t.tool == Tool::TextBox { EditKind::NewBox } else { EditKind::NewText };
    t.editing = Some(Editing { page: i, kind, text: String::new(), style: app.set.text.clone().into(), orig: Default::default(), r, focus: true });
}
fn field_click(app: &mut App, t: &mut Tab, i: usize, w: crate::engine::Widget) {
    if w.readonly { app.toast("This field is read-only.".into()); return; }
    if !(t.info.can(PERM_FORM) || t.info.can(PERM_ANNOT) || t.info.can(PERM_MODIFY)) { app.toast("This document doesn't allow filling in forms.".into()); return; }
    match w.kind {
        WK::Check | WK::Radio => app.edit(t.id, "Fill in form", Some(i), move |d| d.set_field(i, &w, "")),
        WK::Text | WK::Combo | WK::List => t.editing = Some(Editing { page: i, text: w.value.clone(), r: w.r, style: Default::default(), orig: Default::default(), kind: EditKind::Field(Box::new(w)), focus: true }),
        _ => {}
    }
}
pub fn delete_picked(app: &mut App, t: &mut Tab) {
    match t.picked.take() {
        Some(Picked::Annot(p, a)) => app.edit(t.id, "Delete comment", Some(p), move |d| d.delete_annot(p, a.idx)),
        Some(Picked::Item(p, x)) => app.edit(t.id, "Delete", Some(p), move |d| d.delete_items(p, &x.objs)),
        None => {}
    }
}

/// Finish whatever is being typed on the page.
pub fn commit(app: &mut App, t: &mut Tab) {
    let Some(e) = t.editing.take() else { return };
    let (i, id, text) = (e.page, t.id, e.text.clone());
    let blank = text.trim().is_empty();
    match e.kind {
        EditKind::NewText if !blank => {
            let Some(d) = t.page_data(i) else { return };
            let (a, b) = (d.geom.to_display((e.r.l, e.r.b)), d.geom.to_display((e.r.r, e.r.t)));
            let (at, w, st) = ((a.0.min(b.0), a.1.min(b.1)), (a.0 - b.0).abs(), e.style);
            app.edit(id, "Add text", Some(i), move |d| d.add_text(i, at, w, &text, &st));
        }
        EditKind::NewBox if !blank => {
            let mut s = spec_from(AK::Text, e.r, app.set.ink, app.set.width.min(3.), &app.set.author);
            s.text = text; s.style = e.style; s.fill = app.set.fill;
            t.repick = Some((i, e.r));
            app.edit(id, "Text box", Some(i), move |d| d.add_annot(i, &s));
        }
        EditKind::BoxText(a) => {
            if blank { app.edit(id, "Delete comment", Some(i), move |d| d.delete_annot(i, a.idx)); return; }
            let mut s = Spec::of(&a);
            if s.text == text && s.style == e.style { return; }
            s.text = text; s.style = e.style;
            app.edit(id, "Edit text box", Some(i), move |d| d.redo_annot(i, a.idx, &s));
        }
        EditKind::Block { idx, old } => {
            let restyle = (e.style != e.orig).then_some(e.style);
            if old == text && restyle.is_none() { return; }
            if blank { if let Some(x) = t.items.get(&i).and_then(|it| it.1.items.iter().find(|x| x.kind == Kind::Text(idx)).cloned()) { app.edit(id, "Delete text", Some(i), move |d| d.delete_items(i, &x.objs)); } return; }
            app.edit(id, "Edit text", Some(i), move |d| d.set_block(i, idx, &old, &text, restyle));
        }
        EditKind::Note(None) if !blank => { let mut s = spec_from(AK::Note, e.r, app.set.hilite, 1., &app.set.author); s.text = text; app.edit(id, "Note", Some(i), move |d| d.add_annot(i, &s)); }
        EditKind::Note(Some(x)) => app.edit(id, "Edit note", Some(i), move |d| d.set_note(i, x, &text)),
        EditKind::Field(w) if w.value != text => app.edit(id, "Fill in form", Some(i), move |d| d.set_field(i, &w, &text)),
        _ => {}
    }
}

fn editor(app: &mut App, ui: &mut Ui, t: &mut Tab, r: Rect, k: f32) {
    let ctx = ui.ctx().clone();
    let pal = theme::pal(&ctx);
    let Some(mut e) = t.editing.take() else { return };
    let mut done = false;
    let mut drop = false;
    let tid = Id::unique("page-editor");
    match &e.kind {
        EditKind::Note(_) => {
            Area::new(Id::unique("note-pop")).fixed_pos(pos2(r.right() + 8., r.top())).constrain_to(t.view).order(Order::Foreground).show(&ctx, |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(260.);
                    let x = ui.add(TextEdit::multiline(&mut e.text).id(tid).desired_rows(4).desired_width(260.).hint_text("Write a note"));
                    if e.focus { x.request_focus(); e.focus = false; }
                    ui.horizontal(|ui| { if theme::primary(ui, "Save note").clicked() { done = true; } if ui.button("Cancel").clicked() { drop = true; } });
                });
            });
        }
        EditKind::Field(w) if matches!(w.kind, WK::Combo | WK::List) => {
            Area::new(Id::unique("combo-pop")).fixed_pos(r.left_bottom() + vec2(0., 2.)).constrain_to(t.view).order(Order::Foreground).show(&ctx, |ui| {
                Frame::popup(ui.style()).show(ui, |ui| ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                    ui.set_min_width(r.width().max(140.));
                    for o in &w.options { if ui.selectable_label(*o == e.text, o).clicked() { e.text = o.clone(); done = true; } }
                }));
            });
        }
        kind => {
            let field = if let EditKind::Field(w) = kind { Some(w.clone()) } else { None };
            let multi = field.as_ref().is_none_or(|w| w.multiline);
            let size = if field.is_some() { if multi { 11. * k } else { (r.height() * 0.62).clamp(9., 14. * k) } } else { e.style.size * k };
            let fam = if field.is_some() { FontFamily::Proportional } else { app.page_font(&ctx, &e.style) };
            let grow = field.is_none();
            let wide = if grow { r.width().max(80.) + if matches!(kind, EditKind::Block { .. }) { size * 0.6 } else { 0. } } else { r.width() };
            // One-line text isn't wrapped when saved unless it reaches the page edge, so don't wrap it here either.
            let wide = if matches!(kind, EditKind::Block { .. }) && r.height() < size * 1.9 && !e.text.contains('\n') {
                let need = ctx.fonts_mut(|f| f.layout_no_wrap(e.text.clone(), FontId::new(size.clamp(4., 300.), fam.clone()), Color32::BLACK).size().x) + size;
                wide.max(need.min(t.view.right() - r.left() - 24.))
            } else { wide };
            let box_ = Rect::from_min_size(r.min, vec2(wide, r.height().max(size * 1.3)));
            let mut left = false;
            let ink = if grow { col([e.style.color[0], e.style.color[1], e.style.color[2], 255]) } else { Color32::BLACK };
            // Dark ink needs a light sheet and vice versa, so what's typed is always readable.
            let light = ink.r() as u32 * 3 + ink.g() as u32 * 6 + ink.b() as u32 > 1900;
            Area::new(Id::unique("page-edit-area")).fixed_pos(box_.min).constrain(false).order(Order::Middle).show(&ctx, |ui| {
                ui.set_clip_rect(t.view);
                let te = if multi { TextEdit::multiline(&mut e.text) } else { TextEdit::singleline(&mut e.text) };
                let te = te.id(tid).font(FontId::new(size.clamp(4., 300.), fam)).text_color(ink).desired_width(wide).desired_rows(1).margin(Margin::ZERO).frame(Frame::NONE.fill(if light { Color32::from_gray(60) } else { Color32::WHITE }).stroke(Stroke::new(1.5, pal.accent)));
                let x = if let Some(w) = &field {
                    // Fill the field itself, with the text line centred in it.
                    ui.painter().rect(r, 0., Color32::WHITE, Stroke::new(1.5, pal.accent), StrokeKind::Inside);
                    let h = if multi { r.height() - 4. } else { size * 1.35 };
                    ui.put(Rect::from_min_size(pos2(r.left() + 3., if multi { r.top() + 2. } else { r.center().y - h / 2. }), vec2(r.width() - 6., h)), te.password(w.password).desired_width(r.width() - 6.).frame(Frame::NONE))
                } else { ui.add(te) };
                left = x.lost_focus();
                if e.focus { x.request_focus(); e.focus = false; }
            });
            if let Some(w) = field {
                let tab = ui.input(|i| i.key_pressed(Key::Tab));
                if left || tab { done = true; }
                if tab {
                    let (p, next) = (e.page, t.page_data(e.page).and_then(|d| { let n = d.widgets.iter().position(|x| x.idx == w.idx)?; d.widgets[n + 1..].iter().chain(&d.widgets[..n]).find(|x| x.kind == WK::Text && !x.readonly).cloned() }));
                    t.editing = Some(e);
                    commit(app, t);
                    if let Some(w) = next { t.editing = Some(Editing { page: p, text: w.value.clone(), r: w.r, style: Default::default(), orig: Default::default(), kind: EditKind::Field(Box::new(w)), focus: true }); }
                    return;
                }
            }
        }
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) { drop = true; }
    if ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter)) { done = true; }
    if drop { return; }
    t.editing = Some(e);
    if done { commit(app, t); }
}

/// Small bar beside selected text or a picked object.
fn selection_bar(app: &mut App, ui: &mut Ui, t: &mut Tab, pages: &[(usize, Rect)], k: f32, can_mark: bool) {
    if !matches!(t.drag, Drag::None) || t.editing.is_some() { return; }
    let ctx = ui.ctx().clone();
    let spot = |t: &Tab, i: usize, q: &R| pages.iter().find(|(j, _)| *j == i).and_then(|(_, r)| Some(rect_scr(&t.page_data(i)?.geom.turned(t.turn), *r, k, q)));
    let bar = |at: Rect, add: &mut dyn FnMut(&mut Ui)| {
        let y = if at.top() - 46. > t.view.top() { at.top() - 46. } else { (at.bottom() + 10.).min(t.view.bottom() - 46.) };
        Area::new(Id::unique("sel-bar")).fixed_pos(pos2(at.left().max(t.view.left() + 6.), y)).constrain_to(t.view).order(Order::Middle).show(&ctx, |ui| {
            Frame::popup(ui.style()).inner_margin(4.).show(ui, |ui| ui.horizontal(|ui| { ui.spacing_mut().item_spacing.x = 2.; add(ui) }));
        });
    };
    if let Some(s) = t.sel.filter(|s| s.a != s.b && t.tool == Tool::Select) {
        let p = s.ordered().0.0;
        let Some(at) = t.sel_rects(p).first().and_then(|q| spot(t, p, q)).filter(|r| r.intersects(t.view)) else { return };
        let mut act = 0;
        let copy = t.info.can(PERM_COPY);
        bar(at, &mut |ui| {
            if theme::tool(ui, icons::COPY, "", false, copy, "Copy (Ctrl+C)").clicked() { act = 1; }
            if theme::tool(ui, icons::HIGHLIGHTER, "", false, can_mark, "Highlight").clicked() { act = 2; }
            if theme::tool(ui, icons::UNDERLINE, "", false, can_mark, "Underline").clicked() { act = 3; }
            if theme::tool(ui, icons::STRIKETHROUGH, "", false, can_mark, "Strike through").clicked() { act = 4; }
            if theme::tool(ui, icons::SEARCH, "", false, true, "Search for this").clicked() { act = 5; }
        });
        match act { 1 => ctx.copy_text(t.selected_text()), 2 => mark_selection(app, t, AK::Highlight), 3 => mark_selection(app, t, AK::Underline), 4 => mark_selection(app, t, AK::Strike), 5 => { t.find.q = t.selected_text().trim().chars().take(80).collect(); app.open_search(t); } _ => {} }
    } else if let Some(pk) = t.picked.clone() {
        let Some(at) = spot(t, pk.page(), &pk.rect()).filter(|r| r.intersects(t.view)) else { return };
        let mut act = 0;
        bar(at.expand(6.), &mut |ui| {
            match &pk {
                Picked::Annot(_, a) => { if can_mark && theme::tool(ui, if a.kind == AK::Text { icons::TYPE } else { icons::MESSAGE_SQUARE }, "", false, true, if a.kind == AK::Text { "Edit text" } else { "Edit note" }).clicked() { act = 1; } }
                Picked::Item(_, i) => match i.kind {
                    Kind::Text(_) => { if theme::tool(ui, icons::TYPE, "Edit text", false, true, "Edit this paragraph (Enter)").clicked() { act = 2; } }
                    Kind::Image => { if theme::tool(ui, icons::REPLACE, "Replace", false, true, "Replace this image").clicked() { act = 3; } if theme::tool(ui, icons::DOWNLOAD, "", false, true, "Save this image as a file").clicked() { act = 4; } }
                    _ => {}
                },
            }
            if theme::tool(ui, icons::TRASH_2, "", false, true, "Delete (Del)").clicked() { act = 9; }
        });
        match (act, pk) {
            (1, Picked::Annot(p, a)) => open_annot(t, p, &a),
            (2, Picked::Item(p, i)) => edit_block(t, p, &i),
            (3, Picked::Item(p, i)) => app.replace_image(t.id, p, i.objs[0]),
            (4, Picked::Item(p, i)) => app.save_picture(t.id, p, i.objs[0]),
            (9, _) => delete_picked(app, t),
            _ => {}
        }
    }
}
fn context_menu(app: &mut App, t: &mut Tab, resp: &Response, at: Option<(usize, P)>, can_mark: bool) {
    let menu = Id::unique("ctx-spot");
    if resp.secondary_clicked() { if let Some(a) = at { resp.ctx.data_mut(|d| d.insert_temp(menu, a)); } }
    resp.context_menu(|ui| {
        let (pg, p): (usize, P) = ui.data(|d| d.get_temp(menu)).unwrap_or((t.page, (0., 0.)));
        if t.sel.is_some_and(|s| s.a != s.b) {
            if ui.add_enabled(t.info.can(PERM_COPY), Button::new("Copy")).clicked() { ui.ctx().copy_text(t.selected_text()); ui.close(); }
            for (n, a) in [("Highlight", AK::Highlight), ("Underline", AK::Underline), ("Strike through", AK::Strike)] { if ui.add_enabled(can_mark, Button::new(n)).clicked() { mark_selection(app, t, a); ui.close(); } }
            ui.separator();
        }
        if let Some(a) = t.page_data(pg).and_then(|d| hit_annot(&d, p, 3.).cloned()) {
            if ui.add_enabled(can_mark, Button::new("Edit comment…")).clicked() { open_annot(t, pg, &a); ui.close(); }
            if ui.add_enabled(can_mark, Button::new("Delete comment")).clicked() { let x = a.idx; app.edit(t.id, "Delete comment", Some(pg), move |d| d.delete_annot(pg, x)); ui.close(); }
            ui.separator();
        }
        if ui.add_enabled(can_mark, Button::new("Add note here")).clicked() { t.editing = Some(Editing { page: pg, kind: EditKind::Note(None), text: String::new(), style: Default::default(), orig: Default::default(), r: R { l: p.0, b: p.1 - 20., r: p.0 + 20., t: p.1 }, focus: true }); ui.close(); }
        if ui.button("Bookmark this page…").clicked() { app.dialog_mark(t.id, pg, p.1); ui.close(); }
        if ui.button("Select all text on page").clicked() { if let Some(d) = t.page_data(pg) { t.sel = Some(Sel { a: (pg, 0), b: (pg, d.chars.len()) }); } ui.close(); }
        ui.separator();
        if ui.button("Rotate page right").clicked() { app.edit(t.id, "Rotate page", None, move |d| d.rotate_pages(&[pg], 1)); ui.close(); }
        if ui.button("Delete page").clicked() { app.edit(t.id, "Delete page", None, move |d| d.delete_pages(&[pg])); ui.close(); }
    });
}
