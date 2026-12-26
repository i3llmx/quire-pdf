//! Fitting in with the operating system: one running instance, links, default-app settings.
#[cfg(windows)] mod windows;
#[cfg(windows)] pub use windows::*;
#[cfg(target_os = "macos")] mod macos;
#[cfg(target_os = "macos")] pub use macos::*;

pub const APP: &str = "Quire PDF";
/// Only web and mail links are followed; a PDF must never be able to start a program.
pub fn safe_link(uri: &str) -> bool { let l = uri.trim().to_ascii_lowercase(); ["https://", "http://", "mailto:"].iter().any(|p| l.starts_with(p)) }
pub fn open_link(uri: &str) -> bool { let ok = safe_link(uri); if ok { launch(uri.trim()); } ok }
