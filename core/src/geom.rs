//! Points and whole-pixel rectangles.

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}

pub const fn pt(x: f64, y: f64) -> Pt {
    Pt { x, y }
}

impl Pt {
    pub fn dist(self, o: Pt) -> f64 {
        (self.x - o.x).hypot(self.y - o.y)
    }
    pub fn mid(self, o: Pt) -> Pt {
        pt((self.x + o.x) / 2.0, (self.y + o.y) / 2.0)
    }
    pub fn lerp(self, o: Pt, t: f64) -> Pt {
        pt(self.x + (o.x - self.x) * t, self.y + (o.y - self.y) * t)
    }
}

impl std::ops::Add for Pt {
    type Output = Pt;
    fn add(self, o: Pt) -> Pt {
        pt(self.x + o.x, self.y + o.y)
    }
}

impl std::ops::Sub for Pt {
    type Output = Pt;
    fn sub(self, o: Pt) -> Pt {
        pt(self.x - o.x, self.y - o.y)
    }
}

/// Whole pixels, `x1`/`y1` not included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Rect {
    pub const EMPTY: Rect = Rect { x0: 0, y0: 0, x1: 0, y1: 0 };

    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Rect {
        Rect { x0, y0, x1, y1 }
    }
    pub const fn sized(w: u32, h: u32) -> Rect {
        Rect::new(0, 0, w as i32, h as i32)
    }
    /// The smallest rectangle of whole pixels round these points.
    pub fn around(points: impl IntoIterator<Item = Pt>) -> Rect {
        let (mut a, mut b) = (pt(f64::MAX, f64::MAX), pt(f64::MIN, f64::MIN));
        for p in points {
            a = pt(a.x.min(p.x), a.y.min(p.y));
            b = pt(b.x.max(p.x), b.y.max(p.y));
        }
        if a.x > b.x {
            return Rect::EMPTY;
        }
        Rect::new(a.x.floor() as i32, a.y.floor() as i32, b.x.ceil() as i32, b.y.ceil() as i32)
    }
    pub fn is_empty(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
    pub fn w(self) -> i32 {
        (self.x1 - self.x0).max(0)
    }
    pub fn h(self) -> i32 {
        (self.y1 - self.y0).max(0)
    }
    pub fn and(self, o: Rect) -> Rect {
        let r = Rect::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1));
        if r.is_empty() {
            Rect::EMPTY
        } else {
            r
        }
    }
    pub fn or(self, o: Rect) -> Rect {
        if self.is_empty() {
            o
        } else if o.is_empty() {
            self
        } else {
            Rect::new(self.x0.min(o.x0), self.y0.min(o.y0), self.x1.max(o.x1), self.y1.max(o.y1))
        }
    }
    pub fn grow(self, n: i32) -> Rect {
        if self.is_empty() {
            self
        } else {
            Rect::new(self.x0 - n, self.y0 - n, self.x1 + n, self.y1 + n)
        }
    }
    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
}

/// Which of the keys that change what the mouse does are held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// Moves, turns and scales points: `x' = a*x + c*y + e`, `y' = b*x + d*y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Affine {
    pub const IDENTITY: Affine = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    pub fn translate(x: f64, y: f64) -> Affine {
        Affine { e: x, f: y, ..Affine::IDENTITY }
    }
    pub fn scale(x: f64, y: f64) -> Affine {
        Affine { a: x, d: y, ..Affine::IDENTITY }
    }
    pub fn rotate(radians: f64) -> Affine {
        let (s, c) = radians.sin_cos();
        Affine { a: c, b: s, c: -s, d: c, e: 0.0, f: 0.0 }
    }
    /// This one first, then `next`.
    pub fn then(self, next: Affine) -> Affine {
        Affine {
            a: next.a * self.a + next.c * self.b,
            b: next.b * self.a + next.d * self.b,
            c: next.a * self.c + next.c * self.d,
            d: next.b * self.c + next.d * self.d,
            e: next.a * self.e + next.c * self.f + next.e,
            f: next.b * self.e + next.d * self.f + next.f,
        }
    }
    pub fn apply(self, p: Pt) -> Pt {
        pt(self.a * p.x + self.c * p.y + self.e, self.b * p.x + self.d * p.y + self.f)
    }
    pub fn inverse(self) -> Option<Affine> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-9 {
            return None;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        Some(Affine { a, b, c, d, e: -(a * self.e + c * self.f), f: -(b * self.e + d * self.f) })
    }
    /// Only whole-pixel moves, so pixels can be copied as they are.
    pub fn whole_pixel_move(self) -> Option<(i32, i32)> {
        let still = (self.a - 1.0).abs() < 1e-9 && (self.d - 1.0).abs() < 1e-9 && self.b.abs() < 1e-9 && self.c.abs() < 1e-9;
        let whole = (self.e - self.e.round()).abs() < 1e-6 && (self.f - self.f.round()).abs() < 1e-6;
        (still && whole).then(|| (self.e.round() as i32, self.f.round() as i32))
    }
}
