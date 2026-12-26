//! Writes a one-page blank PDF: the starting point for "PDF from photos" on Android.
fn main() { quire::ffi::load(&quire::engine::dll_path()).unwrap(); quire::engine::Doc::blank((595., 842.)).unwrap().save(std::path::Path::new(&std::env::args().nth(1).unwrap())).unwrap(); }
