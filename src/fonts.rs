//! Installed fonts: lookup by family, measuring, fallback for missing glyphs, and shaping.
use crate::engine::{Doc, Res};
use crate::ffi::*;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub struct Style { pub family: String, pub bold: bool, pub italic: bool, pub size: f32, pub color: [u8; 4] }
impl Default for Style { fn default() -> Self { Style { family: "Arial".into(), bold: false, italic: false, size: 12., color: [0, 0, 0, 255] } } }

#[derive(Clone, Debug)]
struct Entry { family: String, bold: bool, italic: bool, path: String, idx: u32 }
pub struct Loaded { pub key: String, pub data: Vec<u8> }

fn norm(s: &str) -> String { s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect() }

static INDEX: LazyLock<Vec<Entry>> = LazyLock::new(index);

#[cfg(windows)]
fn index() -> Vec<Entry> {
    use windows::Win32::System::Registry::*;
    let mut out = vec![];
    let dir = std::env::var("WINDIR").unwrap_or("C:\\Windows".into()) + "\\Fonts\\";
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        for (name, file) in reg_values(root, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts") {
            let low = file.to_lowercase();
            if !(low.ends_with(".ttf") || low.ends_with(".ttc")) { continue; }
            let path = if file.contains('\\') { file.clone() } else { format!("{dir}{file}") };
            for (i, part) in name.split(" (").next().unwrap_or("").split('&').enumerate() {
                let (mut fam, mut bold, mut italic) = (part.trim().to_string(), false, false);
                loop {
                    let t = fam.trim_end();
                    if let Some(x) = t.strip_suffix(" Italic").or(t.strip_suffix(" Oblique")) { italic = true; fam = x.into(); }
                    else if let Some(x) = t.strip_suffix(" Bold") { bold = true; fam = x.into(); }
                    else if let Some(x) = t.strip_suffix(" Regular") { fam = x.into(); }
                    else { break; }
                }
                if !fam.is_empty() { out.push(Entry { family: fam, bold, italic, path: path.clone(), idx: i as u32 }); }
            }
        }
    }
    out
}
#[cfg(windows)]
pub fn reg_values(root: windows::Win32::System::Registry::HKEY, path: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    use windows::{Win32::{Foundation::*, System::Registry::*}, core::{HSTRING, PWSTR}};
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut k) != ERROR_SUCCESS { return out; }
        for i in 0.. {
            let (mut name, mut data) = ([0u16; 512], [0u16; 1024]);
            let (mut nl, mut dl, mut ty) = (512u32, 2048u32, 0u32);
            let r = RegEnumValueW(k, i, Some(PWSTR(name.as_mut_ptr())), &mut nl, None, Some(&mut ty), Some(data.as_mut_ptr() as *mut u8), Some(&mut dl));
            if r == ERROR_NO_MORE_ITEMS { break; }
            if r != ERROR_SUCCESS || ty != 1 { if i > 20000 { break; } continue; }
            out.push((String::from_utf16_lossy(&name[..nl as usize]), String::from_utf16_lossy(&data[..dl as usize / 2]).trim_end_matches('\0').to_string()));
        }
        let _ = RegCloseKey(k);
    }
    out
}

/// Elsewhere, look through the font folders. Only the few tables that name a font are read.
#[cfg(not(windows))]
fn index() -> Vec<Entry> {
    let mut dirs: Vec<std::path::PathBuf> = if cfg!(target_os = "android") { vec!["/system/fonts".into(), "/product/fonts".into()] } else { vec!["/System/Library/Fonts".into(), "/Library/Fonts".into(), "/usr/share/fonts".into()] };
    if let Some(h) = std::env::var_os("HOME") { dirs.push(std::path::Path::new(&h).join("Library/Fonts")); }
    let mut out = vec![];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() { dirs.push(p); continue; }
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ttf") || x.eq_ignore_ascii_case("ttc")) { let _ = names(&p, &mut out); }
        }
    }
    out.sort_by(|a: &Entry, b| (a.family.as_str(), a.path.len()).cmp(&(b.family.as_str(), b.path.len())));
    out
}
/// Read family and style for each face in a font file, skipping faces without TrueType outlines.
#[cfg_attr(windows, allow(dead_code))]
fn names(p: &std::path::Path, out: &mut Vec<Entry>) -> std::io::Result<()> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(p)?;
    let mut get = |at: u64, n: usize| -> std::io::Result<Vec<u8>> { let mut b = vec![0; n]; f.seek(SeekFrom::Start(at))?; f.read_exact(&mut b)?; Ok(b) };
    let u16at = |b: &[u8], o: usize| b.get(o..o + 2).map_or(0, |v| u16::from_be_bytes([v[0], v[1]])) as usize;
    let u32at = |b: &[u8], o: usize| b.get(o..o + 4).map_or(0, |v| u32::from_be_bytes([v[0], v[1], v[2], v[3]])) as u64;
    let h = get(0, 12)?;
    let faces: Vec<u64> = if h.starts_with(b"ttcf") { let n = (u32at(&h, 8) as usize).min(64); let t = get(12, n * 4)?; (0..n).map(|i| u32at(&t, i * 4)).collect() } else { vec![0] };
    for (idx, at) in faces.into_iter().enumerate() {
        let n = u16at(&get(at, 12)?, 4).min(128);
        let t = get(at + 12, n * 16)?;
        let find = |tag: &[u8]| t.chunks(16).find(|r| r.starts_with(tag)).map(|r| (u32at(r, 8), u32at(r, 12) as usize));
        let (Some(name), Some(_)) = (find(b"name"), find(b"glyf")) else { continue };
        let b = get(name.0, name.1.min(1 << 20))?;
        let store = u16at(&b, 4);
        // Preferred family (16) over the legacy one (1); English Windows names first, then Macintosh ones.
        let pick = |ids: &[usize]| ids.iter().find_map(|id| (0..u16at(&b, 2)).map(|i| 6 + 12 * i).filter(|r| u16at(&b, r + 6) == *id).filter_map(|r| {
            let (plat, lang, len, off) = (u16at(&b, r), u16at(&b, r + 4), u16at(&b, r + 8), u16at(&b, r + 10));
            let v = b.get(store + off..store + off + len)?;
            let s = if plat == 1 { v.iter().map(|c| *c as char).collect() } else { char::decode_utf16(v.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]]))).map(|c| c.unwrap_or(' ')).collect::<String>() };
            Some((if plat == 3 && lang == 0x409 { 0 } else if plat == 1 && lang == 0 { 1 } else { 2 }, s))
        }).min().map(|x| x.1));
        let (Some(family), style) = (pick(&[16, 1]), pick(&[17, 2]).unwrap_or_default().to_lowercase()) else { continue };
        if family.starts_with('.') { continue; }
        // Weights other than regular and bold ("Light", "Condensed") are separate families to us, as on Windows.
        let (bold, italic) = (style.split(' ').any(|w| w == "bold"), style.contains("italic") || style.contains("oblique"));
        let extra: Vec<&str> = style.split(' ').filter(|w| !matches!(*w, "" | "bold" | "italic" | "oblique" | "regular" | "roman" | "book" | "normal" | "plain")).collect();
        let family = if extra.is_empty() { family } else { format!("{family} {}", extra.iter().map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" ")) };
        out.push(Entry { family, bold, italic, path: p.display().to_string(), idx: idx as u32 });
    }
    Ok(())
}
/// What to use when a common font isn't installed.
fn stand_in(n: &str) -> &'static str {
    if cfg!(target_os = "android") { match n { "timesnewroman" | "georgia" | "cambria" => "Noto Serif", "couriernew" | "consolas" => "Droid Sans Mono", "segoescript" => "Dancing Script", _ => "Roboto" } }
    else { match n { "calibri" | "segoeui" => "Helvetica Neue", "cambria" => "Times New Roman", "consolas" => "Menlo", "segoescript" => "Snell Roundhand", _ => "Arial" } }
}
pub fn families() -> Vec<String> {
    let mut v: Vec<String> = INDEX.iter().map(|e| e.family.clone()).collect();
    v.sort_by_key(|s| s.to_lowercase());
    v.dedup();
    v
}
pub fn known(family: &str) -> bool { let n = norm(family); INDEX.iter().any(|e| norm(&e.family) == n) }

static CACHE: LazyLock<Mutex<HashMap<String, Option<Arc<Loaded>>>>> = LazyLock::new(Default::default);
pub fn get(family: &str, bold: bool, italic: bool) -> Option<Arc<Loaded>> {
    let n = norm(family);
    let find = |n: &str| INDEX.iter().filter(|e| norm(&e.family) == n).min_by_key(|e| (e.bold != bold) as u8 * 2 + (e.italic != italic) as u8);
    let e = find(&n).or_else(|| find(&norm(stand_in(&n))))?;
    let key = format!("{}|{}", e.path, e.idx);
    CACHE.lock().unwrap().entry(key.clone()).or_insert_with(|| {
        let raw = std::fs::read(&e.path).ok()?;
        let data = if raw.starts_with(b"ttcf") { unpack_ttc(&raw, e.idx)? } else { raw };
        let f = ttf_parser::Face::parse(&data, 0).ok()?;
        f.tables().glyf?; // PDFium embeds these as TrueType outlines
        Some(Arc::new(Loaded { key, data }))
    }).clone()
}
/// Copy one face out of a font collection into a standalone file, which is what a PDF needs.
fn unpack_ttc(b: &[u8], idx: u32) -> Option<Vec<u8>> {
    let u32at = |o: usize| Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?));
    let n = u32at(8)?;
    let base = u32at(12 + 4 * (idx.min(n - 1)) as usize)? as usize;
    let tables = u16::from_be_bytes(b.get(base + 4..base + 6)?.try_into().ok()?) as usize;
    let mut head = b.get(base..base + 12 + 16 * tables)?.to_vec();
    let mut body: Vec<u8> = vec![];
    for i in 0..tables {
        let r = 12 + 16 * i;
        let (off, len) = (u32at(base + r + 8)? as usize, u32at(base + r + 12)? as usize);
        let at = (head.len() + body.len()) as u32;
        head[r + 8..r + 12].copy_from_slice(&at.to_be_bytes());
        body.extend_from_slice(b.get(off..off + len)?);
        while body.len() % 4 != 0 { body.push(0); }
    }
    head.extend(body);
    Some(head)
}

/// Best system match for a PDF font name such as "ABCDEF+TimesNewRomanPS-BoldMT".
pub fn match_pdf(name: &str, weight: i32, flags: i32, italic: bool) -> (String, bool, bool) {
    let base = name.split_once('+').map_or(name, |x| if x.0.len() == 6 { x.1 } else { name });
    let low = base.to_lowercase();
    let bold = low.contains("bold") || low.contains("black") || low.contains("heavy") || weight >= 600;
    let ital = low.contains("italic") || low.contains("oblique") || italic;
    let mut n = norm(base);
    for s in ["bolditalic", "boldoblique", "bold", "italic", "oblique", "regular", "psmt", "mt", "ps"] { n = n.replace(s, ""); }
    let alias = |n: &str| match n {
        "helvetica" | "helveticaneue" | "arial" | "liberationsans" | "nimbussans" => "Arial", "times" | "timesnewroman" | "timesroman" | "liberationserif" => "Times New Roman",
        "courier" | "couriernew" | "couriernewps" => "Courier New", "symbol" | "zapfdingbats" => "Segoe UI Symbol", _ => "",
    }.to_string();
    let a = alias(&n);
    if !a.is_empty() { return (a, bold, ital); }
    if let Some(e) = INDEX.iter().find(|e| norm(&e.family) == n) { return (e.family.clone(), bold, ital); }
    let fam = if flags & 1 != 0 || low.contains("mono") { "Courier New" } else if flags & 2 != 0 || low.contains("roman") || low.starts_with("cm") { "Times New Roman" } else { "Arial" };
    (fam.into(), bold, ital)
}

pub enum Code { Text(String), Glyphs(Vec<u32>) }
pub struct Piece { pub font: Arc<Loaded>, pub code: Code, pub x: f32, pub y: f32, pub w: f32 }

#[cfg(target_os = "macos")]
const FALLBACK: &[&str] = &["Arial", "Arial Unicode MS", "Helvetica Neue", "Geeza Pro", "Apple Symbols", "Menlo", "Kohinoor Devanagari", "Thonburi"];
#[cfg(target_os = "android")]
const FALLBACK: &[&str] = &["Roboto", "Noto Naskh Arabic", "Noto Naskh Arabic UI", "Noto Sans Arabic", "Noto Sans Hebrew", "Noto Serif", "Noto Sans Symbols", "Noto Sans Devanagari", "Noto Sans Thai", "Droid Sans Fallback", "Droid Sans Mono"];
#[cfg(not(any(target_os = "macos", target_os = "android")))]
const FALLBACK: &[&str] = &["Segoe UI", "Arial", "Segoe UI Symbol", "Segoe UI Historic", "MS Gothic", "Microsoft YaHei", "Malgun Gothic", "Nirmala UI", "Leelawadee UI", "Ebrima", "Gadugi", "Segoe UI Emoji"];
fn complex(c: char) -> bool { matches!(c as u32, 0x590..=0x8ff | 0x900..=0x109f | 0x1780..=0x17ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff) }
pub fn is_rtl(s: &str) -> bool { s.chars().find(|c| c.is_alphabetic()).is_some_and(|c| matches!(c as u32, 0x590..=0x8ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff)) }

/// Lay out one line. Returns positioned pieces (each in a single font) and the total width.
pub fn line(text: &str, st: &Style) -> (Vec<Piece>, f32) {
    let mut faces: Vec<Arc<Loaded>> = get(&st.family, st.bold, st.italic).into_iter().collect();
    let mut tried = 0;
    let mut out: Vec<Piece> = vec![];
    let mut x = 0.;
    let text: String = text.chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| !c.is_control()).collect();
    let mut face_for = |c: char| -> Option<usize> {
        loop {
            if let Some(i) = faces.iter().position(|f| ttf_parser::Face::parse(&f.data, 0).is_ok_and(|f| f.glyph_index(c).is_some())) { return Some(i); }
            if tried >= FALLBACK.len() { return if faces.is_empty() { None } else { Some(0) }; }
            if let Some(f) = get(FALLBACK[tried], st.bold, st.italic) { faces.push(f); }
            tried += 1;
        }
    };
    // Split into same-font segments, in visual order when right-to-left text is present.
    let mut segs: Vec<(usize, String, bool)> = vec![];
    let mut split = |s: &str, rtl: bool, segs: &mut Vec<(usize, String, bool)>| {
        let mut part: Vec<(usize, String, bool)> = vec![];
        for c in s.chars() {
            let Some(mut f) = face_for(c) else { continue };
            if let Some(l) = part.last_mut() {
                if c == ' ' { f = l.0; }
                if l.0 == f { l.1.push(c); continue; }
            }
            part.push((f, c.to_string(), rtl));
        }
        if rtl { part.reverse(); }
        segs.extend(part);
    };
    if text.chars().any(complex) {
        let b = unicode_bidi::BidiInfo::new(&text, None);
        for p in &b.paragraphs {
            let (levels, runs) = b.visual_runs(p, p.range.clone());
            for r in runs { split(&text[r.clone()], levels[r.start].is_rtl(), &mut segs); }
        }
    } else { split(&text, false, &mut segs); }
    for (f, s, rtl) in segs {
        let font = faces[f].clone();
        let Ok(face) = ttf_parser::Face::parse(&font.data, 0) else { continue };
        let k = st.size / face.units_per_em() as f32;
        let (code, w) = if s.chars().any(complex) {
            let Some(rb) = rustybuzz::Face::from_slice(&font.data, 0) else { continue };
            let mut b = rustybuzz::UnicodeBuffer::new();
            b.push_str(&s);
            b.guess_segment_properties();
            b.set_direction(if rtl { rustybuzz::Direction::RightToLeft } else { rustybuzz::Direction::LeftToRight });
            let g = rustybuzz::shape(&rb, &[], b);
            // One piece per stretch the font's own advances place correctly; marks and dots get their own spot.
            let (mut pen, mut end) = (x, f32::NAN);
            for (i, q) in g.glyph_infos().iter().zip(g.glyph_positions()) {
                let (gx, gy) = (pen + q.x_offset as f32 * k, q.y_offset as f32 * k);
                let adv = face.glyph_hor_advance(ttf_parser::GlyphId(i.glyph_id as u16)).unwrap_or(0) as f32 * k;
                match out.last_mut() {
                    Some(Piece { code: Code::Glyphs(v), y, w, .. }) if (gx - end).abs() < 0.01 && (*y - gy).abs() < 0.01 => { v.push(i.glyph_id); *w += adv; }
                    _ => out.push(Piece { font: font.clone(), code: Code::Glyphs(vec![i.glyph_id]), x: gx, y: gy, w: adv }),
                }
                end = gx + adv;
                pen += q.x_advance as f32 * k;
            }
            x = pen;
            continue;
        } else {
            let w: u32 = s.chars().map(|c| face.glyph_index(c).and_then(|g| face.glyph_hor_advance(g)).unwrap_or(0) as u32).sum();
            (Code::Text(s), w as f32 * k)
        };
        out.push(Piece { font, code, x, y: 0., w });
        x += w;
    }
    (out, x)
}
pub fn width(text: &str, st: &Style) -> f32 { line(text, st).1 }

/// Break text into lines no wider than `max` (points). Existing newlines are kept.
pub fn wrap(text: &str, st: &Style, max: f32) -> Vec<String> {
    let mut out = vec![];
    for para in text.replace('\r', "").split('\n') {
        let mut cur = String::new();
        for word in para.split(' ') {
            let next = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if cur.is_empty() || width(&next, st) <= max { cur = next; } else { out.push(std::mem::replace(&mut cur, word.to_string())); }
            while width(&cur, st) > max && cur.chars().count() > 1 {
                let mut n = cur.chars().count() - 1;
                while n > 1 && width(&cur.chars().take(n).collect::<String>(), st) > max { n -= 1; }
                out.push(cur.chars().take(n).collect());
                cur = cur.chars().skip(n).collect();
            }
        }
        out.push(cur);
    }
    out
}

/// Glyph → text map for copying and searching. Where several characters share a glyph the plainest
/// wins (a hyphen, not a soft hyphen), and shaped Arabic forms map back to their base letters.
fn to_unicode(f: &ttf_parser::Face) -> String {
    use std::collections::BTreeMap;
    let mut m: BTreeMap<u16, (u32, String)> = BTreeMap::new();
    let Some(t) = f.tables().cmap else { return String::new() };
    for s in t.subtables.into_iter().filter(|s| s.is_unicode()) {
        s.codepoints(|c| {
            let (Some(g), Some(ch)) = (s.glyph_index(c), char::from_u32(c)) else { return };
            let form = matches!(c, 0xfb1d..=0xfdff | 0xfe70..=0xfeff | 0xf900..=0xfaff);
            let odd = matches!(c, 0xa0 | 0xad | 0x2000..=0x200f | 0x2010 | 0x2011 | 0x2028..=0x202f | 0xe000..=0xf8ff);
            let rank = c + if form { 1 << 24 } else if odd { 1 << 25 } else { 0 };
            if c < 32 || m.get(&g.0).is_some_and(|x| x.0 <= rank) { return; }
            let text = if form { use unicode_normalization::UnicodeNormalization; std::iter::once(ch).nfkc().filter(|c| *c != ' ').collect() } else { ch.to_string() };
            m.insert(g.0, (rank, text));
        });
    }
    let mut o = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
    let v: Vec<_> = m.into_iter().filter(|x| x.0 != 0).collect();
    for part in v.chunks(100) {
        o += &format!("{} beginbfchar\n", part.len());
        for (g, (_, s)) in part { o += &format!("<{g:04X}> <{}>\n", s.encode_utf16().map(|u| format!("{u:04X}")).collect::<String>()); }
        o += "endbfchar\n";
    }
    o + "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n"
}

impl Doc {
    fn font(&mut self, f: &Loaded) -> Res<H> {
        if let Some(h) = self.fonts.get(&f.key) { return Ok(*h); }
        let face = ttf_parser::Face::parse(&f.data, 0).map_err(|e| e.to_string())?;
        let ids: Vec<u8> = (0..face.number_of_glyphs()).flat_map(|g| g.to_be_bytes()).collect();
        let cmap = std::ffi::CString::new(to_unicode(&face)).unwrap();
        let h = unsafe { FPDFText_LoadCidType2Font(self.h, f.data.as_ptr(), f.data.len() as u32, cmap.as_ptr(), ids.as_ptr(), ids.len() as u32) };
        if h.is_null() { return Err("A font couldn't be added to this document.".into()); }
        self.fonts.insert(f.key.clone(), h);
        Ok(h)
    }
    /// Create text objects for one line. `m` maps the line's own frame (baseline start at 0,0) to page space.
    pub fn text_objs(&mut self, text: &str, st: &Style, m: [f32; 6]) -> Res<Vec<H>> {
        let mut out = vec![];
        for p in line(text, st).0 {
            let f = self.font(&p.font)?;
            unsafe {
                let o = FPDFPageObj_CreateTextObj(self.h, f, st.size);
                let ok = match &p.code {
                    Code::Text(s) => {
                        let face = ttf_parser::Face::parse(&p.font.data, 0).map_err(|e| e.to_string())?;
                        let g: Vec<u32> = s.chars().map(|c| face.glyph_index(c).map_or(0, |g| g.0 as u32)).collect();
                        FPDFText_SetCharcodes(o, g.as_ptr(), g.len())
                    }
                    Code::Glyphs(g) => FPDFText_SetCharcodes(o, g.as_ptr(), g.len()),
                };
                if ok == 0 { FPDFPageObj_Destroy(o); return Err("That text couldn't be written with this font.".into()); }
                let mx = Matrix { a: m[0], b: m[1], c: m[2], d: m[3], e: m[4] + m[0] * p.x + m[2] * p.y, f: m[5] + m[1] * p.x + m[3] * p.y };
                FPDFPageObj_SetMatrix(o, &mx);
                let c = st.color;
                FPDFPageObj_SetFillColor(o, c[0] as u32, c[1] as u32, c[2] as u32, c[3] as u32);
                out.push(o);
            }
        }
        Ok(out)
    }
}
