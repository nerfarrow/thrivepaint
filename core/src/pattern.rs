//! Fills made of two colours: eight by eight pixels, over and over.
//! The names are the ones every Windows program has for them; the dots are our own.

use crate::Px;

/// What a fill is made of. 0 is one solid colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Fill(pub u8);

/// What to put on a pixel.
#[derive(Clone, Copy, Debug)]
pub struct Paint {
    pub fill: Fill,
    pub front: Px,
    pub back: Px,
}

impl Paint {
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> Px {
        if self.fill.on(x, y) { self.front } else { self.back }
    }
}

impl Fill {
    pub fn all() -> impl Iterator<Item = Fill> {
        (0..=PATTERNS.len() as u8).map(Fill)
    }

    pub fn label(self) -> &'static str {
        match self.0 {
            0 => "Solid Color",
            n => PATTERNS[n as usize - 1].0,
        }
    }

    /// Whether the front colour is here.
    #[inline]
    pub fn on(self, x: i32, y: i32) -> bool {
        match self.0 {
            0 => true,
            n => PATTERNS[n as usize - 1].1[(y & 7) as usize] >> (7 - (x & 7)) & 1 == 1,
        }
    }
}

/// So many of the 64 dots, spread as evenly as they go.
const fn spread(n: u8) -> [u8; 8] {
    let mut rows = [0u8; 8];
    let mut y = 0;
    while y < 8 {
        let mut x = 0;
        while x < 8 {
            // The place of a dot in the order they are filled in: the bits of x^y and y, the
            // lowest first.
            let (q, mut order, mut b) = (x ^ y, 0, 0);
            while b < 3 {
                order = order << 2 | ((q >> b & 1) << 1) | (y >> b & 1);
                b += 1;
            }
            if order < n {
                rows[y as usize] |= 1 << (7 - x);
            }
            x += 1;
        }
        y += 1;
    }
    rows
}

const PATTERNS: [(&str, [u8; 8]); 53] = [
    ("Horizontal", [0xff, 0, 0, 0, 0, 0, 0, 0]),
    ("Vertical", [0x80; 8]),
    ("Forward Diagonal", [0x80, 0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x01]),
    ("Backward Diagonal", [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80]),
    ("Large Grid", [0xff, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80]),
    ("Diagonal Cross", [0x81, 0x42, 0x24, 0x18, 0x18, 0x24, 0x42, 0x81]),
    ("5 Percent", spread(3)),
    ("10 Percent", spread(6)),
    ("20 Percent", spread(13)),
    ("25 Percent", spread(16)),
    ("30 Percent", spread(19)),
    ("40 Percent", spread(26)),
    ("50 Percent", spread(32)),
    ("60 Percent", spread(38)),
    ("70 Percent", spread(45)),
    ("75 Percent", spread(48)),
    ("80 Percent", spread(51)),
    ("90 Percent", spread(58)),
    ("Light Downward Diagonal", [0x88, 0x44, 0x22, 0x11, 0x88, 0x44, 0x22, 0x11]),
    ("Light Upward Diagonal", [0x11, 0x22, 0x44, 0x88, 0x11, 0x22, 0x44, 0x88]),
    ("Dark Downward Diagonal", [0xcc, 0x66, 0x33, 0x99, 0xcc, 0x66, 0x33, 0x99]),
    ("Dark Upward Diagonal", [0x33, 0x66, 0xcc, 0x99, 0x33, 0x66, 0xcc, 0x99]),
    ("Wide Downward Diagonal", [0xe0, 0x70, 0x38, 0x1c, 0x0e, 0x07, 0x83, 0xc1]),
    ("Wide Upward Diagonal", [0x07, 0x0e, 0x1c, 0x38, 0x70, 0xe0, 0xc1, 0x83]),
    ("Light Vertical", [0x88; 8]),
    ("Light Horizontal", [0xff, 0, 0, 0, 0xff, 0, 0, 0]),
    ("Narrow Vertical", [0xaa; 8]),
    ("Narrow Horizontal", [0xff, 0, 0xff, 0, 0xff, 0, 0xff, 0]),
    ("Dark Vertical", [0xcc; 8]),
    ("Dark Horizontal", [0xff, 0xff, 0, 0, 0xff, 0xff, 0, 0]),
    ("Dashed Downward Diagonal", [0x88, 0x44, 0x22, 0x11, 0, 0, 0, 0]),
    ("Dashed Upward Diagonal", [0x11, 0x22, 0x44, 0x88, 0, 0, 0, 0]),
    ("Dashed Horizontal", [0xf0, 0, 0, 0, 0x0f, 0, 0, 0]),
    ("Dashed Vertical", [0x80, 0x80, 0x80, 0x80, 0x08, 0x08, 0x08, 0x08]),
    ("Small Confetti", [0x80, 0x08, 0x40, 0x02, 0x10, 0x01, 0x20, 0x04]),
    ("Large Confetti", [0xb1, 0x30, 0x03, 0x1b, 0xd8, 0xc0, 0x0c, 0x8d]),
    ("Zig Zag", [0x81, 0x42, 0x24, 0x18, 0x81, 0x42, 0x24, 0x18]),
    ("Wave", [0, 0x18, 0xa4, 0x03, 0, 0x18, 0xa4, 0x03]),
    ("Diagonal Brick", [0x01, 0x02, 0x04, 0x08, 0x18, 0x24, 0x42, 0x81]),
    ("Horizontal Brick", [0xff, 0x80, 0x80, 0x80, 0xff, 0x08, 0x08, 0x08]),
    ("Weave", [0x88, 0x54, 0x22, 0x45, 0x88, 0x15, 0x22, 0x51]),
    ("Plaid", [0xaa, 0x55, 0xaa, 0x55, 0xf0, 0xf0, 0xf0, 0xf0]),
    ("Divot", [0, 0x10, 0x08, 0x10, 0, 0x01, 0x80, 0x01]),
    ("Dotted Grid", [0xaa, 0, 0x80, 0, 0x80, 0, 0x80, 0]),
    ("Dotted Diamond", [0x80, 0, 0x22, 0, 0x08, 0, 0x22, 0]),
    ("Shingle", [0x03, 0x84, 0x48, 0x30, 0x0c, 0x02, 0x01, 0x01]),
    ("Trellis", [0xff, 0x66, 0xff, 0x99, 0xff, 0x66, 0xff, 0x99]),
    ("Sphere", [0x77, 0x89, 0x8f, 0x8f, 0x77, 0x98, 0xf8, 0xf8]),
    ("Small Grid", [0xff, 0x88, 0x88, 0x88, 0xff, 0x88, 0x88, 0x88]),
    ("Small Checker Board", [0xcc, 0xcc, 0x33, 0x33, 0xcc, 0xcc, 0x33, 0x33]),
    ("Large Checker Board", [0xf0, 0xf0, 0xf0, 0xf0, 0x0f, 0x0f, 0x0f, 0x0f]),
    ("Outlined Diamond", [0x82, 0x44, 0x28, 0x10, 0x28, 0x44, 0x82, 0x01]),
    ("Solid Diamond", [0, 0x10, 0x38, 0x7c, 0xfe, 0x7c, 0x38, 0x10]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages_are_what_they_say() {
        let dots = |f: Fill| (0..8).flat_map(|y| (0..8).map(move |x| (x, y))).filter(|(x, y)| f.on(*x, *y)).count();
        for f in Fill::all().filter(|f| f.label().ends_with("Percent")) {
            let say: f64 = f.label().split(' ').next().unwrap().parse().unwrap();
            assert!((dots(f) as f64 / 0.64 - say).abs() < 1.0, "{} has {}", f.label(), dots(f));
        }
        assert_eq!((dots(Fill(0)), Fill(1).on(-5, -8), Fill(1).on(-5, -7)), (64, true, false));
        // Half is a chess board.
        let half = Fill::all().find(|f| f.label() == "50 Percent").unwrap();
        assert!((0..8).all(|y| (0..8).all(|x| half.on(x, y) == ((x + y) % 2 == 0))));
    }
}
