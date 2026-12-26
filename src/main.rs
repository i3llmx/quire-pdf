#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use quire::{app, settings::Settings, shell};

fn main() -> eframe::Result {
    let started = std::time::Instant::now();
    #[cfg(target_os = "macos")]
    shell::prepare();
    let files: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with("--")).map(|a| std::path::absolute(&a).map(|p| p.display().to_string()).unwrap_or(a)).collect();
    if shell::hand_off(&if files.is_empty() { vec!["--focus".into()] } else { files.clone() }) { return Ok(()); }
    let boot = app::boot(files);
    let set = Settings::load();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    let view = eframe::egui::ViewportBuilder::default().with_title(shell::APP).with_icon(icon).with_inner_size(set.window.unwrap_or([1280., 820.])).with_min_inner_size([780., 480.]).with_maximized(set.maximized).with_drag_and_drop(true);
    eframe::run_native(shell::APP, eframe::NativeOptions { viewport: view, centered: set.window.is_none(), system_font_fallback: true, ..Default::default() }, Box::new(move |cc| Ok(Box::new(app::App::new(cc, boot, started)))))
}
