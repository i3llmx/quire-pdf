//! Preferences, kept in a plain JSON file under %APPDATA%\Quire PDF. Nothing is ever sent anywhere.
use crate::fonts::Style;
use crate::geom::P;
use crate::tab::Flow;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Serialize, Deserialize)]
pub struct TextSet { pub family: String, pub bold: bool, pub italic: bool, pub size: f32, pub color: [u8; 4] }
impl From<TextSet> for Style { fn from(t: TextSet) -> Style { Style { family: t.family, bold: t.bold, italic: t.italic, size: t.size, color: t.color } } }
#[derive(Clone, Serialize, Deserialize)]
pub enum Sig { /** strokes in 0..1, and width/height */ Ink(Vec<Vec<P>>, f32), Typed(String), Image(PathBuf) }
#[derive(Clone, Serialize, Deserialize)]
pub struct Recent { pub path: PathBuf, pub page: usize }
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub author: String, pub dark: bool, pub night: bool, pub flow: Flow, pub ink: [u8; 4], pub hilite: [u8; 4], pub fill: Option<[u8; 4]>, pub width: f32,
    pub text: TextSet, pub recent: Vec<Recent>, pub sigs: Vec<Sig>, pub side: Option<u8>, pub side_w: f32, pub window: Option<[f32; 2]>, pub maximized: bool, pub hide_default_tip: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Settings { author: std::env::var("USERNAME").or(std::env::var("USER")).unwrap_or_default(), dark: false, night: false, flow: Flow::Scroll, ink: [214, 48, 49, 255], hilite: [255, 209, 71, 255], fill: None, width: 1.5,
            text: TextSet { family: "Arial".into(), bold: false, italic: false, size: 12., color: [20, 20, 20, 255] }, recent: vec![], sigs: vec![], side: Some(0), side_w: 200., window: None, maximized: false, hide_default_tip: false }
    }
}
pub fn dir() -> PathBuf { std::env::var_os("QUIRE_DATA").map(PathBuf::from).unwrap_or_else(|| {
    if cfg!(target_os = "macos") { PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support/Quire PDF") }
    else { PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Quire PDF") }
}) }
impl Settings {
    pub fn load() -> Settings { std::fs::read(dir().join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
    pub fn save(&self) {
        let _ = std::fs::create_dir_all(dir());
        if let Ok(b) = serde_json::to_vec_pretty(self) { let _ = crate::engine::write_safely(&dir().join("settings.json"), &b); }
    }
    pub fn visited(&mut self, p: &std::path::Path, page: usize) {
        self.recent.retain(|r| r.path != p);
        self.recent.insert(0, Recent { path: p.into(), page });
        self.recent.truncate(20);
    }
}
