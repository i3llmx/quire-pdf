//! Look and feel: palette, fonts, and the few custom widgets the app uses everywhere.
use eframe::egui::*;

#[derive(Clone, Copy)]
pub struct Pal { pub bar: Color32, pub strip: Color32, pub canvas: Color32, pub line: Color32, pub text: Color32, pub dim: Color32, pub accent: Color32, pub on_accent: Color32, pub soft: Color32, pub hover: Color32, pub raised: Color32, pub warn: Color32 }
const fn c(v: u32) -> Color32 { Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8) }
pub const LIGHT: Pal = Pal { bar: c(0xe9edee), strip: c(0xfafbfb), canvas: c(0xd6dcdd), line: c(0xcdd5d6), text: c(0x1b2628), dim: c(0x566669), accent: c(0x0b6e78), on_accent: c(0xffffff), soft: c(0xd3e8ea), hover: c(0xe6edee), raised: c(0xffffff), warn: c(0xb3401f) };
pub const DARK: Pal = Pal { bar: c(0x15191a), strip: c(0x1e2425), canvas: c(0x101314), line: c(0x323b3d), text: c(0xe3eaeb), dim: c(0x9aa9ac), accent: c(0x4fb7c2), on_accent: c(0x06262a), soft: c(0x1d4146), hover: c(0x2a3335), raised: c(0x262d2f), warn: c(0xf08a68) };
pub fn pal(ctx: &Context) -> Pal { if ctx.global_style().visuals.dark_mode { DARK } else { LIGHT } }

pub fn install(ctx: &Context) {
    let mut f = FontDefinitions::default();
    f.font_data.insert("icons".into(), std::sync::Arc::new(FontData::from_static(include_bytes!("../assets/lucide.ttf"))));
    f.families.insert(FontFamily::Name("icons".into()), vec!["icons".into()]);
    // The system's own interface font, regular and bold.
    let win = std::env::var("WINDIR").unwrap_or("C:\\Windows".into());
    let (reg, bold) = if cfg!(windows) { ((format!("{win}\\Fonts\\segoeui.ttf"), 0), (format!("{win}\\Fonts\\seguisb.ttf"), 0)) } else { (("/System/Library/Fonts/HelveticaNeue.ttc".into(), 0), ("/System/Library/Fonts/HelveticaNeue.ttc".into(), 1)) };
    let read = |(p, i): (String, u32)| std::fs::read(p).ok().map(|b| { let mut d = FontData::from_owned(b); d.index = i; std::sync::Arc::new(d) });
    if let Some(d) = read(reg) { f.font_data.insert("ui".into(), d); f.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "ui".into()); }
    let mut fam = f.families[&FontFamily::Proportional].clone();
    if let Some(d) = read(bold) { f.font_data.insert("uib".into(), d); fam.insert(0, "uib".into()); }
    f.families.insert(FontFamily::Name("bold".into()), fam);
    ctx.set_fonts(f);
}
pub fn apply(ctx: &Context, dark: bool) {
    ctx.set_theme(if dark { Theme::Dark } else { Theme::Light });
    let p = if dark { DARK } else { LIGHT };
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(6., 6.);
        s.spacing.button_padding = vec2(10., 5.);
        s.spacing.interact_size = vec2(32., 28.);
        s.spacing.text_edit_width = 220.;
        for (t, z) in [(TextStyle::Body, 13.5), (TextStyle::Button, 13.5), (TextStyle::Small, 11.5), (TextStyle::Heading, 18.)] { s.text_styles.insert(t, FontId::proportional(z)); }
        let v = &mut s.visuals;
        v.override_text_color = Some(p.text);
        v.panel_fill = p.strip;
        v.window_fill = p.raised;
        v.window_stroke = Stroke::new(1., p.line);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.extreme_bg_color = if dark { c(0x14191a) } else { c(0xffffff) };
        v.selection.bg_fill = p.accent.gamma_multiply(if dark { 0.45 } else { 0.28 });
        v.selection.stroke = Stroke::new(1., p.accent);
        v.hyperlink_color = p.accent;
        for (w, bg, st) in [(&mut v.widgets.noninteractive, p.strip, p.line), (&mut v.widgets.inactive, p.hover, p.line), (&mut v.widgets.hovered, p.soft, p.accent), (&mut v.widgets.active, p.soft, p.accent), (&mut v.widgets.open, p.soft, p.accent)] {
            w.bg_fill = bg; w.weak_bg_fill = bg; w.bg_stroke = Stroke::new(1., st); w.corner_radius = CornerRadius::same(6); w.fg_stroke = Stroke::new(1.3, p.text); w.expansion = 0.;
        }
    });
}
/// Shortcut names as the keyboard in front of the user shows them.
pub fn keys(s: &str) -> std::borrow::Cow<'_, str> { if cfg!(target_os = "macos") { s.replace("Ctrl+Shift+", "⇧⌘").replace("Ctrl+Y", "⇧⌘Z").replace("Ctrl+Tab", "⌃Tab").replace("Ctrl+", "⌘").replace("Ctrl ", "⌘ ").replace("Alt+", "⌥").replace("Delete", "⌫").into() } else { s.into() } }
pub fn icon(s: &str, size: f32) -> RichText { RichText::new(s).font(FontId::new(size, FontFamily::Name("icons".into()))) }
pub fn bold(s: impl Into<String>, size: f32) -> RichText { RichText::new(s).font(FontId::new(size, FontFamily::Name("bold".into()))) }

/// Flat toolbar button: an icon, optionally with a label beside it.
pub fn tool(ui: &mut Ui, ico: &str, label: &str, on: bool, enabled: bool, tip: &str) -> Response {
    let p = pal(ui.ctx());
    let f = FontId::proportional(13.);
    let g = (!label.is_empty()).then(|| ui.painter().layout_no_wrap(label.into(), f, p.text));
    let w = if let Some(g) = &g { 32. + g.size().x + 9. } else { 32. };
    let (r, resp) = ui.allocate_exact_size(vec2(w, 30.), if enabled { Sense::click() } else { Sense::hover() });
    let resp = resp.on_hover_text(keys(tip).into_owned());
    let info = if label.is_empty() { tip } else { label };
    resp.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, info));
    let fg = if !enabled { p.dim.gamma_multiply(0.5) } else if on { p.accent } else { p.text };
    let bg = if on { p.soft } else if resp.hovered() && enabled { p.hover } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(r, 6., bg);
    if resp.has_focus() { ui.painter().rect_stroke(r, 6., Stroke::new(1.5, p.accent), StrokeKind::Inside); }
    ui.painter().text(pos2(r.left() + 16., r.center().y), Align2::CENTER_CENTER, ico, FontId::new(17., FontFamily::Name("icons".into())), fg);
    if let Some(g) = g { ui.painter().galley_with_override_text_color(pos2(r.left() + 30., r.center().y - g.size().y / 2.), g, fg); }
    resp
}
pub fn primary(ui: &mut Ui, label: &str) -> Response {
    let p = pal(ui.ctx());
    ui.add(Button::new(bold(label, 13.5).color(p.on_accent)).fill(p.accent).stroke(Stroke::NONE).min_size(vec2(88., 32.)))
}
pub fn danger(ui: &mut Ui, label: &str) -> Response {
    let p = pal(ui.ctx());
    ui.add(Button::new(bold(label, 13.5).color(p.strip)).fill(p.warn).stroke(Stroke::NONE).min_size(vec2(88., 32.)))
}
pub fn dim(ui: &mut Ui, s: impl Into<String>) -> Response { let c = pal(ui.ctx()).dim; ui.label(RichText::new(s).color(c)) }
pub fn vline(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9., 30.), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range().shrink(6.), Stroke::new(1., pal(ui.ctx()).line));
}
pub fn swatch(ui: &mut Ui, col: [u8; 4], on: bool, tip: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(22., 30.), Sense::click());
    let p = pal(ui.ctx());
    let k = Color32::from_rgb(col[0], col[1], col[2]);
    ui.painter().circle(r.center(), 8., k, Stroke::new(1., p.dim.gamma_multiply(0.6)));
    if on || resp.has_focus() { ui.painter().circle_stroke(r.center(), 10.5, Stroke::new(2., p.accent)); }
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, tip));
    resp.on_hover_text(tip)
}
