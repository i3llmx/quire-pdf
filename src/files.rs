//! Open, save and folder choosers. Call these on the UI thread; they return the waiting part, to run on
//! another thread. macOS insists its panels are created on the main thread, Windows doesn't mind.
use std::path::PathBuf;
pub type Filters = &'static [(&'static str, &'static [&'static str])];

#[cfg(windows)]
mod imp {
    use super::*;
    pub fn open(title: String, f: Filters, many: bool) -> impl FnOnce() -> Vec<PathBuf> + Send { move || { let mut d = rfd::FileDialog::new().set_title(title); for (n, e) in f { d = d.add_filter(*n, e); } if many { d.pick_files().unwrap_or_default() } else { d.pick_file().into_iter().collect() } } }
    pub fn save(name: String, ext: &'static str, dir: Option<PathBuf>) -> impl FnOnce() -> Option<PathBuf> + Send { move || { let mut d = rfd::FileDialog::new().set_file_name(name).add_filter(ext.to_uppercase(), &[ext]); if let Some(p) = dir { d = d.set_directory(p); } d.save_file() } }
    pub fn folder(title: &'static str) -> impl FnOnce() -> Option<PathBuf> + Send { move || rfd::FileDialog::new().set_title(title).pick_folder() }
}
#[cfg(not(windows))]
mod imp {
    use super::*;
    pub fn open(title: String, f: Filters, many: bool) -> impl FnOnce() -> Vec<PathBuf> + Send {
        let mut d = rfd::AsyncFileDialog::new().set_title(title);
        for (n, e) in f { d = d.add_filter(*n, e); }
        let (a, b) = if many { (Some(d.pick_files()), None) } else { (None, Some(d.pick_file())) };
        move || match (a, b) { (Some(a), _) => pollster::block_on(a).unwrap_or_default().into_iter().map(|h| h.path().into()).collect(), (_, Some(b)) => pollster::block_on(b).into_iter().map(|h| h.path().into()).collect(), _ => vec![] }
    }
    pub fn save(name: String, ext: &'static str, dir: Option<PathBuf>) -> impl FnOnce() -> Option<PathBuf> + Send {
        let mut d = rfd::AsyncFileDialog::new().set_file_name(name).add_filter(ext.to_uppercase(), &[ext]);
        if let Some(p) = dir { d = d.set_directory(p); }
        let f = d.save_file();
        move || pollster::block_on(f).map(|h| h.path().into())
    }
    pub fn folder(title: &'static str) -> impl FnOnce() -> Option<PathBuf> + Send { let f = rfd::AsyncFileDialog::new().set_title(title).pick_folder(); move || pollster::block_on(f).map(|h| h.path().into()) }
}
pub use imp::*;
