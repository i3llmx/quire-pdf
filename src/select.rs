//! Turning touches and clicks into text ranges.
use crate::engine::PageData;
use crate::geom::{P, R};

/// Merge a run of characters into per-line rectangles.
pub fn line_rects(d: &PageData, i: usize, j: usize) -> Vec<R> {
    let n = d.chars.len();
    let upright = d.geom.rot % 2 == 0;
    let mut v: Vec<R> = vec![];
    for c in &d.chars[i.min(n)..j.min(n).max(i.min(n))] {
        if c.gen_ || matches!(c.c, '\r' | '\n') || (c.r.w() <= 0. && c.r.h() <= 0.) { continue; }
        if let Some(l) = v.last_mut() {
            let (o, h, gap) = if upright { (l.t.min(c.r.t) - l.b.max(c.r.b), l.h().min(c.r.h()), (c.r.l - l.r).max(l.l - c.r.r)) } else { (l.r.min(c.r.r) - l.l.max(c.r.l), l.w().min(c.r.w()), (c.r.b - l.t).max(l.b - c.r.t)) };
            if o > h * 0.5 && gap < 3. * h { *l = l.union(&c.r); continue; }
        }
        v.push(c.r);
    }
    v
}
/// Caret position nearest to a display-space point.
pub fn caret(d: &PageData, at: P) -> Option<usize> {
    let mut best = (f32::MAX, 0);
    for (i, c) in d.chars.iter().enumerate() {
        if c.gen_ || (c.r.w() <= 0. && c.r.h() <= 0.) { continue; }
        let (a, b) = (d.geom.to_display((c.r.l, c.r.b)), d.geom.to_display((c.r.r, c.r.t)));
        let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
        let (dx, dy) = ((x0 - at.0).max(at.0 - x1).max(0.), (y0 - at.1).max(at.1 - y1).max(0.));
        let k = dx + dy * 4.;
        if k < best.0 { best = (k, i + (at.0 > (x0 + x1) / 2.) as usize); }
    }
    (best.0 < f32::MAX).then_some(best.1)
}
/// The word (letters, digits, apostrophes) around a caret position.
pub fn word_range(d: &PageData, at: usize) -> Option<(usize, usize)> { run_range(d, at, |c| !(c.is_alphanumeric() || matches!(c, '\'' | '’' | '_'))) }
pub fn run_range(d: &PageData, at: usize, stop: impl Fn(char) -> bool) -> Option<(usize, usize)> {
    let n = d.chars.len();
    if n == 0 { return None; }
    let c = at.min(n - 1);
    let c = if c > 0 && stop(d.chars[c].c) { c - 1 } else { c };
    let (mut a, mut b) = (c, c);
    while a > 0 && !stop(d.chars[a - 1].c) { a -= 1; }
    while b < n && !stop(d.chars[b].c) { b += 1; }
    (b > a).then_some((a, b))
}
