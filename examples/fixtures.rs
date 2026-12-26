//! Rebuilds the small PDFs kept in the repository: the blank page Android starts photo PDFs from, and the form used in tests.
use quire::{engine::*, fonts::Style, geom::R, structure::FieldKind};
use std::path::Path;
fn main() {
    quire::ffi::load(&dll_path()).unwrap();
    Doc::blank((595., 842.)).unwrap().save(Path::new("android/app/src/main/assets/blank.pdf")).unwrap();
    let mut d = Doc::blank((595., 842.)).unwrap();
    d.replace_self().unwrap();
    for (y, t) in [(60., "Name"), (105., "I agree"), (150., "City")] { d.add_text(0, (40., y), 90., t, &Style { size: 13., ..Default::default() }).unwrap(); }
    d.replace_self().unwrap();
    d.add_field(0, R { l: 130., b: 762., r: 380., t: 788. }, "Name", &FieldKind::Text).unwrap();
    d.add_field(0, R { l: 100., b: 719., r: 120., t: 739. }, "Agree", &FieldKind::Check).unwrap();
    d.add_field(0, R { l: 130., b: 672., r: 380., t: 698. }, "City", &FieldKind::Combo(vec!["Cairo".into(), "Paris".into(), "Tokyo".into()])).unwrap();
    d.save(Path::new("tests/fixtures/form.pdf")).unwrap();
}
