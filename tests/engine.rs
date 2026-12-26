use quire::{edit::*, engine::*, fonts::Style, geom::R, structure::*, textedit::Kind};

/// PDFium belongs to one thread, exactly as in the app; every test body runs there.
fn on_engine(f: impl FnOnce() + Send + 'static) {
    type Body = Box<dyn FnOnce() + Send>;
    static TX: std::sync::OnceLock<std::sync::Mutex<std::sync::mpsc::Sender<(Body, std::sync::mpsc::Sender<std::thread::Result<()>>)>>> = std::sync::OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<(Body, std::sync::mpsc::Sender<std::thread::Result<()>>)>();
        std::thread::Builder::new().stack_size(16 << 20).spawn(move || { quire::ffi::load(&dll_path()).unwrap(); for (f, done) in rx { let _ = done.send(std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))); } }).unwrap();
        std::sync::Mutex::new(tx)
    });
    let (done, wait) = std::sync::mpsc::channel();
    tx.lock().unwrap_or_else(|e| e.into_inner()).send((Box::new(f), done)).unwrap();
    if let Err(e) = wait.recv().unwrap() { std::panic::resume_unwind(e); }
}
fn sample() -> Doc { Doc::open(include_bytes!("fixtures/sample.pdf").to_vec(), "").unwrap() }
fn text(d: &mut Doc, p: usize) -> String { d.text(p).unwrap().split_whitespace().collect::<Vec<_>>().join(" ") }
fn reopen(d: &mut Doc, pw: &str) -> Doc { Doc::open(d.bytes().unwrap().to_vec(), pw).unwrap() }
fn shot(d: &mut Doc, p: usize, name: &str) -> Rendered {
    let r = d.image(p, 96., 4000).unwrap();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    quire::export::to_rgb(&r).save(dir.join(format!("{name}.png"))).unwrap();
    r
}
fn diff(a: &Rendered, b: &Rendered) -> usize { a.pixels.iter().zip(&b.pixels).filter(|(a, b)| a != b).count() }
fn block(d: &mut Doc, p: usize, has: &str) -> (usize, quire::textedit::Block, Vec<usize>) {
    let it = d.items(p).unwrap();
    let i = it.blocks.iter().position(|b| b.text.contains(has)).unwrap_or_else(|| panic!("no block with {has:?}: {:#?}", it.blocks.iter().map(|b| &b.text).collect::<Vec<_>>()));
    (i, it.blocks[i].clone(), it.items[i].objs.clone())
}
fn find_rect(d: &mut Doc, p: usize, q: &str) -> R {
    let (s, n) = d.find(p, q, false, false)[0];
    d.page_data(p).unwrap().chars[s..s + n].iter().map(|c| c.r).reduce(|a, b| a.union(&b)).unwrap()
}

#[test]
fn opens_reads_links_and_searches() { on_engine(|| {
    let mut d = sample();
    let i = d.info();
    assert_eq!(i.sizes.len(), 3);
    assert!(!i.modified && !i.encrypted);
    assert!(text(&mut d, 0).contains("annual budget"));
    let pd = d.page_data(0).unwrap();
    assert!(pd.links.iter().any(|l| matches!(&l.to, Target::Uri(u) if u == "https://example.com/info")), "{:?}", pd.links);
    assert!(pd.links.iter().any(|l| matches!(l.to, Target::Page(1, _))), "{:?}", pd.links);
    assert_eq!((0..3).map(|p| d.find(p, "BUDGET", false, false).len()).sum::<usize>(), 3);
    assert_eq!(d.find(0, "BUDGET", true, false).len(), 0);
    assert!(matches!(Doc::open(b"not a pdf".to_vec(), ""), Err(OpenErr::Other(_))));
}) }

#[test]
fn edits_a_word_in_place_and_undoes() { on_engine(|| {
    let mut d = sample();
    let before = shot(&mut d, 0, "edit_before");
    let (i, b, _) = block(&mut d, 0, "committee");
    assert!(b.text.starts_with("The committee reviewed the annual budget on Tuesday"), "{:?}", b.text);
    assert!(b.text.ends_with("main hall."), "{:?}", b.text);
    let new = b.text.replace("Tuesday", "Wednesday");
    d.edit("Edit text", |d| d.set_block(0, i, &b.text, &new, None)).unwrap();
    let mut r = reopen(&mut d, "");
    let t = text(&mut r, 0);
    assert!(t.contains("on Wednesday and agreed") && !t.contains("Tuesday"), "{t}");
    assert!(t.contains("main hall.") && t.contains("Secret account"), "{t}");
    let (_, b2, _) = block(&mut r, 0, "committee");
    assert_eq!(b2.text, new);
    let after = shot(&mut r, 0, "edit_after");
    let n = diff(&before, &after);
    assert!(n > 20 && n < before.pixels.len() / 20, "changed {n}");
    assert!(d.info().modified && d.info().undo.is_some());
    assert!(d.step(true).unwrap());
    assert!(!d.info().modified);
    assert_eq!(diff(&before, &d.image(0, 96., 4000).unwrap()), 0);
    assert!(d.step(false).unwrap());
    assert!(text(&mut d, 0).contains("Wednesday"));
}) }

#[test]
fn long_edit_reflows_inside_the_column() { on_engine(|| {
    let mut d = sample();
    let (i, b, _) = block(&mut d, 0, "committee");
    let new = b.text.replace("spending should", "spending on travel, equipment, consulting fees and Zürich office leases should");
    d.edit("Edit", |d| d.set_block(0, i, &b.text, &new, None)).unwrap();
    let mut r = reopen(&mut d, "");
    shot(&mut r, 0, "edit_reflow");
    let t = text(&mut r, 0);
    assert!(t.contains("take place in the main hall") || t.contains("takes place in the main hall."), "{t}");
    let (_, b2, _) = block(&mut r, 0, "committee");
    assert_eq!(b2.text, new);
    assert!(b2.r.r <= b.r.r + 3., "{:?} vs {:?}", b2.r, b.r);
}) }

#[test]
fn restyles_moves_and_deletes_text() { on_engine(|| {
    let mut d = sample();
    let (i, b, _) = block(&mut d, 0, "Quarterly");
    let st = Style { family: "Arial".into(), bold: true, italic: false, size: 30., color: [200, 0, 0, 255] };
    d.edit("Style", |d| d.set_block(0, i, &b.text, "Annual Report", Some(st))).unwrap();
    let (_, b2, objs) = block(&mut d, 0, "Annual Report");
    assert!((b2.style.size - 30.).abs() < 0.5 && b2.style.color[0] == 200 && b2.style.bold, "{:?}", b2.style);
    d.edit("Move", |d| d.move_items(0, &objs, b2.r, b2.r.offset((100., -20.)))).unwrap();
    let (_, b3, objs) = block(&mut d, 0, "Annual Report");
    assert!((b3.r.l - b2.r.l - 100.).abs() < 1. && (b3.r.t - b2.r.t + 20.).abs() < 1.);
    d.edit("Delete", |d| d.delete_items(0, &objs)).unwrap();
    assert!(!text(&mut reopen(&mut d, ""), 0).contains("Annual Report"));
}) }

#[test]
fn adds_text_in_any_script_and_images() { on_engine(|| {
    let mut d = sample();
    let st = Style { family: "Calibri".into(), size: 18., color: [20, 90, 160, 255], ..Default::default() };
    d.edit("Text", |d| d.add_text(1, (60., 200.), 300., "Hello — naïve café Ω\nمرحبا بالعالم العربي\n日本語テスト שלום", &st)).unwrap();
    let img = Picture::from_rgba(image::RgbaImage::from_fn(120, 60, |x, y| image::Rgba([x as u8 * 2, y as u8 * 4, 128, if x < 60 { 255 } else { 90 }])));
    d.edit("Image", |d| d.add_image(1, R { l: 60., b: 300., r: 180., t: 360. }, &img)).unwrap();
    let mut r = reopen(&mut d, "");
    shot(&mut r, 1, "scripts");
    let t = text(&mut r, 1);
    assert!(t.contains("Hello — naïve café Ω"), "{t}");
    assert!(t.contains("日本語テスト"), "{t}");
    let size = d.bytes().unwrap().len();
    assert!(size < 900_000, "fonts should be subset, file is {size}");
    let it = r.items(1).unwrap();
    let im = it.items.iter().find(|i| i.kind == Kind::Image).expect("image selectable");
    assert!((im.r.l - 60.).abs() < 1. && (im.r.t - 360.).abs() < 1., "{:?}", im.r);
    assert!(r.picture_png(1, im.objs[0]).unwrap().starts_with(b"\x89PNG"));
}) }

#[test]
fn annotations_survive_saving_and_can_be_changed() { on_engine(|| {
    let mut d = sample();
    let q = find_rect(&mut d, 0, "annual budget");
    let clean = d.image(0, 96., 4000).unwrap();
    let mk = |k, r, f: &dyn Fn(&mut Spec)| { let mut s = Spec::new(k, r); s.color = [230, 60, 60, 255]; s.author = "Tester".into(); f(&mut s); s };
    let bx = R { l: 300., b: 300., r: 420., t: 380. };
    let specs = [
        mk(AK::Highlight, q, &|s| { s.quads = vec![q]; s.color = [255, 209, 71, 255] }),
        mk(AK::Underline, q, &|s| s.quads = vec![q.offset((0., -60.))]), mk(AK::Strike, q, &|s| s.quads = vec![q.offset((0., -20.))]), mk(AK::Squiggly, q, &|s| s.quads = vec![q.offset((0., -40.))]),
        mk(AK::Rect, bx, &|s| s.fill = Some([200, 220, 255, 255])), mk(AK::Oval, bx.offset((0., -100.)), &|s| s.width = 3.),
        mk(AK::Ink, bx, &|s| s.ink = vec![vec![(100., 300.), (150., 340.), (200., 300.)]]),
        mk(AK::Note, bx.offset((140., 0.)), &|s| s.text = "Check this — مراجعة".into()),
        mk(AK::Text, R { l: 60., b: 150., r: 240., t: 200. }, &|s| { s.text = "A typed comment that wraps over lines".into(); s.fill = Some([255, 250, 200, 255]); }),
        mk(AK::Stamp, R { l: 300., b: 120., r: 460., t: 160. }, &|s| s.text = "APPROVED".into()),
    ];
    for s in &specs { let n = d.image(0, 96., 4000).unwrap(); d.edit("Comment", |d| d.add_annot(0, s)).unwrap(); assert!(diff(&n, &d.image(0, 96., 4000).unwrap()) > 15, "{:?} isn't visible", s.kind); }
    let mut r = reopen(&mut d, "");
    let img = shot(&mut r, 0, "annots");
    assert!(diff(&clean, &img) > 2000);
    let a = r.page_data(0).unwrap().annots;
    assert_eq!(a.iter().map(|a| a.kind).collect::<Vec<_>>(), specs.iter().map(|s| s.kind).collect::<Vec<_>>());
    assert_eq!(a[7].text, "Check this — مراجعة");
    assert_eq!((a[4].color, a[4].fill, a[7].author.as_str()), ([230, 60, 60, 255], Some([200, 220, 255, 255]), "Tester"));
    // highlight keeps the text underneath readable
    let (s, k) = (r.geom(0).unwrap().to_display(q.center()), 96. / 72.);
    let near: Vec<_> = (-20..20).map(|x| img.pixels[((s.1 * k) as usize) * img.size[0] + (s.0 * k) as usize + (x + 20) as usize - 20]).collect();
    assert!(near.iter().any(|c| c.r() < 90) && near.iter().any(|c| c.r() > 240 && c.b() < 130), "{near:?}");
    for i in [4, 6, 8, 9] {
        let now = r.page_data(0).unwrap().annots;
        let x = now.iter().find(|x| x.kind == a[i].kind).unwrap().clone();
        let to = x.r.offset((25., 30.));
        r.edit("Move", |d| d.move_annot(0, &x, to)).unwrap();
        let y = r.page_data(0).unwrap().annots.into_iter().find(|y| y.kind == x.kind).unwrap();
        assert!((y.r.l - to.l).abs() < 4. && (y.r.b - to.b).abs() < 4., "{:?} {:?} -> {:?}", x.kind, to, y.r);
    }
    shot(&mut r, 0, "annots_moved");
    let n = r.page_data(0).unwrap().annots.len();
    let first = r.page_data(0).unwrap().annots[0].idx;
    r.edit("Delete", |d| d.delete_annot(0, first)).unwrap();
    assert_eq!(r.page_data(0).unwrap().annots.len(), n - 1);
    r.edit("Flatten", |d| d.flatten()).unwrap();
    assert!(r.page_data(0).unwrap().annots.is_empty());
    assert!(diff(&clean, &shot(&mut r, 0, "annots_flat")) > 1500);
}) }

#[test]
fn page_operations() { on_engine(|| {
    let mut d = sample();
    let head = |d: &mut Doc| (0..d.count()).map(|p| text(d, p).split(' ').next().unwrap_or("").to_string()).collect::<Vec<_>>();
    d.edit("Move", |d| d.move_pages(&[2], 0)).unwrap();
    assert_eq!(head(&mut d), ["Appendix", "Quarterly", "Details"]);
    d.edit("Dup", |d| d.duplicate(&[0])).unwrap();
    assert_eq!(head(&mut d), ["Appendix", "Appendix", "Quarterly", "Details"]);
    d.edit("Del", |d| d.delete_pages(&[0, 3])).unwrap();
    assert_eq!(head(&mut d), ["Appendix", "Quarterly"]);
    assert!(d.edit("Del", |d| d.delete_pages(&[0, 1])).is_err());
    d.edit("Blank", |d| d.insert_blank(1, (300., 400.))).unwrap();
    assert_eq!(d.info().sizes[1], (300., 400.));
    let o = sample();
    d.edit("Insert", |d| d.insert_from(3, &o, &[0, 1, 2])).unwrap();
    assert_eq!(d.count(), 6);
    d.edit("Rotate", |d| d.rotate_pages(&[0], 1)).unwrap();
    let s = d.info().sizes;
    assert!(s[0].0 > s[0].1);
    let mut x = d.extract(&[0, 2]).unwrap();
    assert_eq!(head(&mut x), ["Appendix", "Quarterly"]);
    let bx = d.geom(1).unwrap().bx;
    d.edit("Crop", |d| d.crop(&[1], R { l: bx.l + 50., b: bx.b + 50., r: bx.r - 50., t: bx.t - 100. })).unwrap();
    assert_eq!(reopen(&mut d, "").info().sizes[1], (200., 250.));
    d.edit("Uncrop", |d| d.uncrop(&[1])).unwrap();
    assert_eq!(d.info().sizes[1], (300., 400.));
    assert_eq!(parse_range("1-2, 4", 5).unwrap(), [0, 1, 3]);
    assert!(parse_range("9", 5).is_err());
}) }

#[test]
fn content_lands_upright_on_rotated_pages() { on_engine(|| {
    for turn in 1..4 {
        let mut d = sample();
        d.edit("Rotate", |d| d.rotate_pages(&[2], turn)).unwrap();
        let g = d.geom(2).unwrap();
        let blank = d.image(2, 72., 4000).unwrap();
        d.edit("Text", |d| d.add_text(2, (200., 300.), 300., "UPRIGHT", &Style { size: 20., ..Default::default() })).unwrap();
        let now = d.image(2, 72., 4000).unwrap();
        let w = now.size[0];
        let hits: Vec<(usize, usize)> = now.pixels.iter().zip(&blank.pixels).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| (i % w, i / w)).collect();
        let (x0, x1, y0, y1) = (hits.iter().map(|h| h.0).min().unwrap(), hits.iter().map(|h| h.0).max().unwrap(), hits.iter().map(|h| h.1).min().unwrap(), hits.iter().map(|h| h.1).max().unwrap());
        assert!(x1 - x0 > 60 && y1 - y0 < 25 && x0.abs_diff(200) < 5 && y0.abs_diff(304) < 8, "turn {turn} {:?}: {x0}..{x1} {y0}..{y1}", g.rot);
        let (i, b, _) = block(&mut d, 2, "UPRIGHT");
        d.edit("Edit", |d| d.set_block(2, i, &b.text, "UPWARD RIGHT", None)).unwrap();
        assert!(block(&mut d, 2, "UPWARD RIGHT").1.r.hits(&b.r));
    }
}) }

/// Everything readable in the file: decompressed streams and strings, plus the raw bytes.
fn dump(b: &[u8]) -> Vec<u8> {
    let d = lopdf::Document::load_mem(b).unwrap();
    let mut v = b.to_vec();
    for o in d.objects.values() { if let Ok(s) = o.as_stream() { v.extend(s.decompressed_content().unwrap_or_default()); } v.extend(format!("{o:?}").bytes()); }
    v
}
fn has(b: &[u8], s: &str) -> bool { b.windows(s.len()).any(|w| w == s.as_bytes()) }

#[test]
fn redaction_really_removes_content() { on_engine(|| {
    let mut d = sample();
    let st = Style::default();
    // a standard-encoded copy so the raw file can be searched for it, and a form field holding the secret
    d.edit("Field", |d| d.add_field(0, R { l: 300., b: 60., r: 500., t: 90. }, "acct", &FieldKind::Text)).unwrap();
    let w = d.page_data(0).unwrap().widgets[0].clone();
    d.edit("Fill", |d| d.set_field(0, &w, "SEKRET-7731")).unwrap();
    assert!(has(&dump(&d.bytes().unwrap()), "SEKRET-7731"));
    d.edit("T", |d| d.add_text(0, (60., 640.), 400., "keepme then hideme", &st)).unwrap();
    let (a, b) = (find_rect(&mut d, 0, "4417-9920"), find_rect(&mut d, 0, "hideme"));
    let flat = d.edit("Redact", |d| { let f = d.redact(0, &[a, b, w.r.grow(2.)])?; d.scrub_removed()?; Ok(f) }).unwrap();
    assert!(!flat, "plain text shouldn't need the image fallback");
    let mut r = reopen(&mut d, "");
    let t = text(&mut r, 0);
    shot(&mut r, 0, "redacted");
    assert!(!t.contains("4417") && !t.contains("9920") && !t.contains("hideme"), "{t}");
    assert!(t.contains("Secret account number") && t.contains("belongs to Margaret Hollis") && t.contains("keepme"), "{t}");
    let raw = dump(&d.bytes().unwrap());
    assert!(!has(&raw, "SEKRET-7731"));
    assert!(r.page_data(0).unwrap().widgets.is_empty());
}) }
#[test]
fn redacting_part_of_a_picture_flattens_the_page() { on_engine(|| {
    let px = image::RgbImage::from_fn(200, 200, |x, _| if x < 100 { image::Rgb([255, 0, 0]) } else { image::Rgb([0, 0, 255]) });
    let mut d = Doc::from_images(&[Picture::jpeg_from(&px).unwrap()]).unwrap();
    let bx = d.geom(0).unwrap().bx;
    let flat = d.edit("R", |d| { let f = d.redact(0, &[R { r: bx.w() / 2. + 2., ..bx }])?; d.scrub_removed()?; Ok(f) }).unwrap();
    assert!(flat);
    let img = lopdf::Document::load_mem(&d.bytes().unwrap()).unwrap();
    for s in img.objects.values().filter_map(|o| o.as_stream().ok()).filter(|s| s.dict.get(b"Subtype").and_then(|n| n.as_name()).is_ok_and(|n| n == b"Image")) {
        let i = image::load_from_memory(&s.content).unwrap().to_rgb8();
        assert!(!i.pixels().any(|p| p[0] > 150 && p[2] < 80), "red half still in the file");
    }
}) }

#[test]
fn forms_create_fill_reopen() { on_engine(|| {
    let mut d = sample();
    let at = |y: f32| R { l: 100., b: y, r: 300., t: y + 24. };
    for (n, y, k) in [("name", 200., FieldKind::Text), ("agree", 150., FieldKind::Check), ("city", 100., FieldKind::Combo(vec!["Cairo".into(), "Paris".into(), "Zürich".into()]))] {
        d.edit("Field", |d| d.add_field(1, if n == "agree" { R { l: 100., b: y, r: 120., t: y + 20. } } else { at(y) }, n, &k)).unwrap();
    }
    let mut d = reopen(&mut d, "");
    let w = d.page_data(1).unwrap().widgets;
    assert_eq!(w.iter().map(|w| w.kind).collect::<Vec<_>>(), [WK::Text, WK::Check, WK::Combo]);
    d.edit("Fill", |d| d.set_field(1, &w[0], "Amira Tester")).unwrap();
    d.edit("Fill", |d| d.set_field(1, &w[1], "")).unwrap();
    d.edit("Fill", |d| d.set_field(1, &w[2], "Paris")).unwrap();
    let mut r = reopen(&mut d, "");
    shot(&mut r, 1, "forms");
    let w = r.page_data(1).unwrap().widgets;
    assert_eq!((w[0].value.as_str(), w[1].on, w[2].value.as_str()), ("Amira Tester", true, "Paris"));
    r.edit("Fill", |d| d.set_field(1, &w[0], "Changed")).unwrap();
    assert_eq!(r.page_data(1).unwrap().widgets[0].value, "Changed");
    r.edit("Flatten", |d| d.flatten()).unwrap();
    assert!(text(&mut reopen(&mut r, ""), 1).contains("Changed"));
}) }

#[test]
fn passwords_and_permissions() { on_engine(|| {
    let mut d = sample();
    d.edit("Protect", |d| d.protect("open-me", "boss", true, false, false)).unwrap();
    let b = d.bytes().unwrap().to_vec();
    assert_eq!(Doc::open(b.clone(), "").err(), Some(OpenErr::Password));
    assert_eq!(Doc::open(b.clone(), "nope").err(), Some(OpenErr::Password));
    let i = Doc::open(b.clone(), "open-me").unwrap().info();
    assert!(i.encrypted && i.can(PERM_PRINT) && !i.can(PERM_COPY) && !i.can(PERM_MODIFY), "{:b}", i.perms);
    let mut o = Doc::open(b, "boss").unwrap();
    assert!(o.info().can(PERM_MODIFY));
    // edits made while protected stay protected
    o.edit("Rotate", |d| d.rotate_pages(&[0], 1)).unwrap();
    o.edit("T", |d| d.add_text(1, (50., 300.), 200., "stillsafe", &Style::default())).unwrap();
    let b = o.bytes().unwrap().to_vec();
    assert_eq!(Doc::open(b.clone(), "").err(), Some(OpenErr::Password));
    assert!(text(&mut Doc::open(b, "open-me").unwrap(), 1).contains("stillsafe"));
    assert!(o.edit("Mark", |d| d.add_mark("x", 0, 0.)).is_err());
    o.edit("Unprotect", |d| d.unprotect()).unwrap();
    assert!(text(&mut reopen(&mut o, ""), 1).contains("stillsafe"));
    assert!(o.step(true).unwrap());
    assert!(o.info().encrypted);
}) }

#[test]
fn document_tools() { on_engine(|| {
    let mut d = sample();
    let n0 = d.info().marks.len();
    d.edit("Mark", |d| d.add_mark("Résumé", 1, 700.)).unwrap();
    d.edit("Mark", |d| d.add_mark("Two", 2, 700.)).unwrap();
    d.edit("Mark", |d| d.change_mark(&[n0 + 1], Some("Second"))).unwrap();
    let m = d.info().marks;
    assert_eq!(m[n0..].iter().map(|m| m.title.as_str()).collect::<Vec<_>>(), ["Résumé", "Second"]);
    assert!(matches!(m[n0].to, Some(Target::Page(1, _))));
    d.edit("Mark", |d| d.change_mark(&[n0], None)).unwrap();
    assert_eq!(d.info().marks.len(), n0 + 1);
    d.edit("Meta", |d| d.set_meta(&[("Title", "Budget – 2026".into())])).unwrap();
    assert_eq!(d.meta("Title"), "Budget – 2026");
    let all = [0, 1, 2];
    d.edit("Watermark", |d| d.watermark(&all, "CONFIDENTIAL", &Style { size: 60., color: [200, 30, 30, 60], ..Default::default() }, 45., false)).unwrap();
    d.edit("Footer", |d| d.header_footer(&all, &["".into(), "{date}".into(), "".into(), "A{bates}".into(), "".into(), "Page {page} of {pages}".into()], &Style { size: 9., ..Default::default() }, 36., "2026-12-26", (7, 5))).unwrap();
    shot(&mut d, 0, "decorated");
    let t = text(&mut d, 1);
    assert!(t.contains("Page 2 of 3") && t.contains("A00008") && t.contains("2026-12-26") && t.contains("CONFIDENTIAL"), "{t}");
    d.edit("Strip", |d| d.strip_hidden()).unwrap();
    assert_eq!(d.meta("Title"), "");
    let w = d.docx(|_, _| {}).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(w.clone())).unwrap();
    let mut s = String::new();
    std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut s).unwrap();
    assert!(s.contains("Quarterly Report") && s.contains("Margaret Hollis"));
    std::fs::write(std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("out.docx"), w).unwrap();
}) }

#[test]
fn compresses_photos_and_ocrs_scans() { on_engine(|| {
    let mut s = sample();
    let page = quire::export::to_rgb(&s.image(0, 300., 4000).unwrap());
    let mut d = Doc::from_images(&[Picture::jpeg_from(&page).unwrap()]).unwrap();
    assert!(text(&mut d, 0).is_empty());
    let c = d.compress(Squeeze::Small).unwrap();
    assert!(c.len() * 2 < d.bytes().unwrap().len(), "{} vs {}", c.len(), d.bytes().unwrap().len());
    let img = d.image(0, 300., quire::ocr::max_side()).unwrap();
    let words = quire::ocr::read(&img, "").unwrap();
    assert!(words.len() > 40, "{}", words.len());
    let (w, h) = d.geom(0).unwrap().size();
    let words: Vec<_> = words.into_iter().map(|(t, x, y, a, b)| (t, x * w, y * h, a * w, b * h)).collect();
    let before = d.image(0, 96., 4000).unwrap();
    d.edit("OCR", |d| d.text_layer(0, &words)).unwrap();
    assert_eq!(diff(&before, &d.image(0, 96., 4000).unwrap()), 0, "the text layer must be invisible");
    let t = text(&mut d, 0);
    assert!(t.contains("Quarterly Report") && t.contains("Margaret"), "{t}");
    let r = find_rect(&mut d, 0, "Quarterly");
    assert!(r.l < w * 0.2 && r.t > h * 0.85, "{r:?}");
}) }

#[test]
fn survives_damaged_files() { on_engine(|| {
    let good = include_bytes!("fixtures/sample.pdf");
    for k in 1..40 {
        let mut b = good.to_vec();
        if k % 2 == 0 { b.truncate(good.len() * k / 40); } else { let n = b.len(); for j in 0..200 { b[(j * 7919 + k * 104729) % n] ^= 0x5a; } }
        if let Ok(mut d) = Doc::open(b, "") { let _ = d.info(); for p in 0..d.count().min(3) { let _ = d.image(p, 40., 800); let _ = d.page_data(p); let _ = d.items(p); } }
    }
}) }
