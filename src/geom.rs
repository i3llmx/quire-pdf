//! Coordinates. "Page space" is PDF user space: unrotated, origin bottom-left, in points.
//! "Display space" is the page as shown: rotated, origin top-left, in points.
pub type P = (f32, f32);

/// Normalised page-space rectangle (l<=r, b<=t).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct R { pub l: f32, pub b: f32, pub r: f32, pub t: f32 }
impl R {
    pub fn new(a: P, b: P) -> R { R { l: a.0.min(b.0), b: a.1.min(b.1), r: a.0.max(b.0), t: a.1.max(b.1) } }
    pub fn w(&self) -> f32 { self.r - self.l }
    pub fn h(&self) -> f32 { self.t - self.b }
    pub fn center(&self) -> P { ((self.l + self.r) / 2.0, (self.b + self.t) / 2.0) }
    pub fn has(&self, p: P) -> bool { p.0 >= self.l && p.0 <= self.r && p.1 >= self.b && p.1 <= self.t }
    pub fn grow(&self, d: f32) -> R { R { l: self.l - d, b: self.b - d, r: self.r + d, t: self.t + d } }
    pub fn union(&self, o: &R) -> R { R { l: self.l.min(o.l), b: self.b.min(o.b), r: self.r.max(o.r), t: self.t.max(o.t) } }
    pub fn hits(&self, o: &R) -> bool { self.l < o.r && o.l < self.r && self.b < o.t && o.b < self.t }
    pub fn contains(&self, o: &R) -> bool { self.l <= o.l && self.r >= o.r && self.b <= o.b && self.t >= o.t }
    pub fn offset(&self, d: P) -> R { R { l: self.l + d.0, r: self.r + d.0, b: self.b + d.1, t: self.t + d.1 } }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Geom { pub bx: R, /** quarter turns clockwise */ pub rot: i32 }
impl Geom {
    pub fn turned(self, extra: i32) -> Geom { Geom { bx: self.bx, rot: (self.rot + extra).rem_euclid(4) } }
    pub fn size(&self) -> (f32, f32) { if self.rot % 2 == 0 { (self.bx.w(), self.bx.h()) } else { (self.bx.h(), self.bx.w()) } }
    pub fn to_display(&self, (x, y): P) -> P {
        let b = &self.bx;
        match self.rot { 0 => (x - b.l, b.t - y), 1 => (y - b.b, x - b.l), 2 => (b.r - x, y - b.b), _ => (b.t - y, b.r - x) }
    }
    pub fn to_page(&self, (x, y): P) -> P {
        let b = &self.bx;
        match self.rot { 0 => (x + b.l, b.t - y), 1 => (y + b.l, x + b.b), 2 => (b.r - x, y + b.b), _ => (b.r - y, b.t - x) }
    }
    /// Page-space rectangle for a display-space one.
    pub fn rect_to_page(&self, a: P, b: P) -> R { R::new(self.to_page(a), self.to_page(b)) }
    /// Matrix taking an upright local frame (x right, y up as the reader sees it) at page-space `o` into page space.
    pub fn upright(&self, o: P) -> [f32; 6] {
        let (c, s) = match self.rot { 0 => (1., 0.), 1 => (0., 1.), 2 => (-1., 0.), _ => (0., -1.) };
        [c, s, -s, c, o.0, o.1]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn display_roundtrip_and_upright() {
        for rot in 0..4 {
            let g = Geom { bx: R { l: 10., b: 20., r: 110., t: 220. }, rot };
            for p in [(10., 20.), (30., 200.), (110., 220.)] {
                let q = g.to_page(g.to_display(p));
                assert!((q.0 - p.0).abs() < 1e-3 && (q.1 - p.1).abs() < 1e-3);
            }
            // moving "right" in the upright frame must move right on screen, "up" must move up
            let m = g.upright((50., 50.));
            let o = g.to_display((50., 50.));
            let r = g.to_display((50. + m[0], 50. + m[1]));
            let u = g.to_display((50. + m[2], 50. + m[3]));
            assert!((r.0 - o.0 - 1.).abs() < 1e-3 && (r.1 - o.1).abs() < 1e-3, "rot {rot}");
            assert!((u.1 - o.1 + 1.).abs() < 1e-3 && (u.0 - o.0).abs() < 1e-3, "rot {rot}");
        }
    }
}
