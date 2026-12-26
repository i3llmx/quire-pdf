//! Builds a large PDF for performance checks: cargo run --release --example stress -- out.pdf 1500
use quire::{edit::Picture, engine::*, fonts::Style, geom::R};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    quire::ffi::load(&dll_path()).unwrap();
    let n: usize = a[2].parse().unwrap();
    let mut d = Doc::blank((595., 842.)).unwrap();
    let body = "Pack my box with five dozen liquor jugs while the quick brown fox jumps over the lazy dog, then files a detailed quarterly report. ".repeat(24);
    for k in 0..10u32 {
        if k > 0 { d.insert_blank(k as usize, (595., 842.)).unwrap(); }
        d.add_text(k as usize, (50., 40.), 495., &format!("Section {k}\n{body}"), &Style { size: 10., ..Default::default() }).unwrap();
        let img = image::RgbImage::from_fn(1600, 1000, |x, y| image::Rgb([(x * (k + 1) / 7) as u8 ^ (y / 3) as u8, (y / 4) as u8, ((x + y) / 9) as u8]));
        if k % 2 == 0 { d.add_image(k as usize, R { l: 50., b: 40., r: 545., t: 349. }, &Picture::jpeg_from(&img).unwrap()).unwrap(); }
    }
    d.replace_self().unwrap();
    let src = Doc::open(d.bytes().unwrap().to_vec(), "").unwrap();
    while d.count() < n { let at = d.count(); d.insert_from(at, &src, &(0..10.min(n - at)).collect::<Vec<_>>()).unwrap(); }
    d.replace_self().unwrap();
    d.save(std::path::Path::new(&a[1])).unwrap();
    println!("{} pages, {} MB", d.count(), d.bytes().unwrap().len() >> 20);
}
