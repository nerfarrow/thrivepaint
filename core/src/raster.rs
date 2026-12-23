//! A picture cut into square tiles that are shared until somebody writes to one.
//! Copying a whole layer is then nearly free, and that is what undo is made of:
//! every step back is a full copy of the picture that only holds its own changed tiles.

use crate::geom::Rect;
use crate::Px;
use rayon::prelude::*;
use std::sync::Arc;

pub const TILE: usize = 128;
pub type Tile = [Px; TILE * TILE];

#[derive(Clone)]
pub struct Raster {
    pub w: u32,
    pub h: u32,
    /// How many tiles across.
    tw: usize,
    /// `None` is a tile with nothing in it: fully see-through.
    tiles: Vec<Option<Arc<Tile>>>,
}

fn blank_tile() -> Arc<Tile> {
    // Straight onto the heap: a tile is 64 KB and threads have small stacks.
    let v: Box<[Px]> = vec![[0u8; 4]; TILE * TILE].into_boxed_slice();
    let b: Box<Tile> = v.try_into().expect("a tile's worth of pixels");
    Arc::from(b)
}

impl Raster {
    pub fn new(w: u32, h: u32) -> Raster {
        let (tw, th) = ((w as usize).div_ceil(TILE), (h as usize).div_ceil(TILE));
        Raster { w, h, tw, tiles: vec![None; tw * th] }
    }

    pub fn filled(w: u32, h: u32, px: Px) -> Raster {
        let mut r = Raster::new(w, h);
        if px != [0; 4] {
            let mut t = blank_tile();
            Arc::make_mut(&mut t).fill(px);
            r.tiles.fill(Some(t));
        }
        r
    }

    /// From rows of pixels, left to right, top to bottom.
    pub fn from_pixels(w: u32, h: u32, px: &[Px]) -> Raster {
        assert_eq!(px.len(), w as usize * h as usize);
        let mut r = Raster::new(w, h);
        let (tw, wz, hz) = (r.tw, w as usize, h as usize);
        r.tiles.par_iter_mut().enumerate().for_each(|(i, slot)| {
            let (x0, y0) = ((i % tw) * TILE, (i / tw) * TILE);
            let n = TILE.min(wz - x0);
            let rows = TILE.min(hz - y0);
            let row = |y: usize| &px[(y0 + y) * wz + x0..][..n];
            if (0..rows).all(|y| row(y).iter().all(|p| p[3] == 0)) {
                return;
            }
            let mut t = blank_tile();
            let d = Arc::make_mut(&mut t);
            for y in 0..rows {
                d[y * TILE..][..n].copy_from_slice(row(y));
            }
            *slot = Some(t);
        });
        r
    }

    pub fn to_pixels(&self) -> Vec<Px> {
        let mut out = vec![[0; 4]; self.w as usize * self.h as usize];
        if self.w > 0 {
            out.par_chunks_mut(self.w as usize).enumerate().for_each(|(y, row)| self.read_row(0, y as i32, row));
        }
        out
    }

    pub fn bounds(&self) -> Rect {
        Rect::sized(self.w, self.h)
    }

    pub fn get(&self, x: i32, y: i32) -> Px {
        if !self.bounds().contains(x, y) {
            return [0; 4];
        }
        let (x, y) = (x as usize, y as usize);
        match &self.tiles[y / TILE * self.tw + x / TILE] {
            Some(t) => t[y % TILE * TILE + x % TILE],
            None => [0; 4],
        }
    }

    /// Fills `out` with the pixels from `x`, `y` rightwards. Outside the picture is see-through.
    pub fn read_row(&self, x: i32, y: i32, out: &mut [Px]) {
        out.fill([0; 4]);
        if y < 0 || y >= self.h as i32 {
            return;
        }
        let y = y as usize;
        let (mut at, end) = (x.max(0), (x + out.len() as i32).min(self.w as i32));
        while at < end {
            let ax = at as usize;
            let n = (TILE - ax % TILE).min((end - at) as usize);
            if let Some(t) = &self.tiles[y / TILE * self.tw + ax / TILE] {
                out[(at - x) as usize..][..n].copy_from_slice(&t[y % TILE * TILE + ax % TILE..][..n]);
            }
            at += n as i32;
        }
    }

    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    pub fn tile(&self, i: usize) -> Option<&Arc<Tile>> {
        self.tiles[i].as_ref()
    }

    pub fn tile_rect(&self, i: usize) -> Rect {
        let (x, y) = (((i % self.tw) * TILE) as i32, ((i / self.tw) * TILE) as i32);
        Rect::new(x, y, (x + TILE as i32).min(self.w as i32), (y + TILE as i32).min(self.h as i32))
    }

    /// The tile as it is here and nowhere else, ready to be written to.
    fn own(slot: &mut Option<Arc<Tile>>) -> &mut Tile {
        Arc::make_mut(slot.get_or_insert_with(blank_tile))
    }

    /// Runs `f(x, y, row)` over every row of every tile that `area` touches, tiles in parallel.
    /// `x`, `y` is where the row starts. Only pixels inside `area` and the picture are handed out.
    pub fn edit(&mut self, area: Rect, f: impl Fn(i32, i32, &mut [Px]) + Sync) {
        self.edit_some(area, false, f);
    }

    /// The same, but tiles with nothing in them stay that way.
    pub fn edit_held(&mut self, area: Rect, f: impl Fn(i32, i32, &mut [Px]) + Sync) {
        self.edit_some(area, true, f);
    }

    fn edit_some(&mut self, area: Rect, held: bool, f: impl Fn(i32, i32, &mut [Px]) + Sync) {
        let area = area.and(self.bounds());
        if area.is_empty() {
            return;
        }
        let tw = self.tw;
        let (tx0, tx1) = (area.x0 as usize / TILE, (area.x1 as usize - 1) / TILE);
        let (ty0, ty1) = (area.y0 as usize / TILE, (area.y1 as usize - 1) / TILE);
        self.tiles[ty0 * tw..(ty1 + 1) * tw].par_iter_mut().enumerate().for_each(|(i, slot)| {
            let (tx, ty) = (i % tw, ty0 + i / tw);
            if tx < tx0 || tx > tx1 || (held && slot.is_none()) {
                return;
            }
            let (ox, oy) = ((tx * TILE) as i32, (ty * TILE) as i32);
            let r = Rect::new(ox, oy, ox + TILE as i32, oy + TILE as i32).and(area);
            let t = Raster::own(slot);
            for y in r.y0..r.y1 {
                let at = (y - oy) as usize * TILE + (r.x0 - ox) as usize;
                f(r.x0, y, &mut t[at..][..r.w() as usize]);
            }
        });
    }

    /// A square of `n` by `n` tiles at a time: `make` is told what part of the picture that is (no more
    /// than `area`) and comes back with its new pixels, or with nothing; `put` writes them into each row.
    /// With `held`, squares with nothing in them are passed over.
    pub fn remake(&mut self, area: Rect, n: usize, held: bool, make: impl Fn(Rect) -> Option<Vec<Px>> + Sync, put: impl Fn(i32, i32, &mut [Px], &[Px]) + Sync) {
        let area = area.and(self.bounds());
        let of_tiles = self.tiles_in(area);
        let Some(first) = of_tiles.first() else { return };
        let (x0, y0) = (first % self.tw, first / self.tw);
        let across = ((area.x1 as usize - 1) / TILE - x0) / n + 1;
        let down = ((area.y1 as usize - 1) / TILE - y0) / n + 1;
        // Each square takes its tiles along and brings them back.
        type Taken = Vec<(usize, Option<Arc<Tile>>)>;
        let mut squares: Vec<(Rect, Taken)> = vec![(Rect::EMPTY, vec![]); across * down];
        for i in of_tiles {
            let s = &mut squares[(i / self.tw - y0) / n * across + (i % self.tw - x0) / n];
            s.0 = s.0.or(self.tile_rect(i).and(area));
            s.1.push((i, self.tiles[i].take()));
        }
        let tw = self.tw;
        squares.par_iter_mut().for_each(|(all, tiles)| {
            if held && tiles.iter().all(|t| t.1.is_none()) {
                return;
            }
            let Some(new) = make(*all) else { return };
            for (i, slot) in tiles {
                let (ox, oy) = ((*i % tw * TILE) as i32, (*i / tw * TILE) as i32);
                let r = Rect::new(ox, oy, ox + TILE as i32, oy + TILE as i32).and(*all);
                let t = Raster::own(slot);
                let w = r.w() as usize;
                for y in r.y0..r.y1 {
                    let from = (y - all.y0) as usize * all.w() as usize + (r.x0 - all.x0) as usize;
                    let at = (y - oy) as usize * TILE + (r.x0 - ox) as usize;
                    put(r.x0, y, &mut t[at..][..w], &new[from..][..w]);
                }
            }
        });
        for (i, t) in squares.into_iter().flat_map(|s| s.1) {
            self.tiles[i] = t;
        }
    }

    /// Puts `from`'s tiles back wherever `area` touches them (the whole tile each time).
    pub fn restore(&mut self, from: &Raster, area: Rect) {
        for i in self.tiles_in(area) {
            self.tiles[i] = from.tiles[i].clone();
        }
    }

    pub fn tiles_in(&self, area: Rect) -> Vec<usize> {
        let a = area.and(self.bounds());
        if a.is_empty() {
            return vec![];
        }
        let (tx0, tx1) = (a.x0 as usize / TILE, (a.x1 as usize - 1) / TILE);
        let (ty0, ty1) = (a.y0 as usize / TILE, (a.y1 as usize - 1) / TILE);
        (ty0..=ty1).flat_map(|ty| (tx0..=tx1).map(move |tx| (tx, ty))).map(|(tx, ty)| ty * self.tw + tx).collect()
    }

    /// Where two pictures of one size differ, to the tile.
    pub fn changed_from(&self, o: &Raster) -> Rect {
        if (self.w, self.h) != (o.w, o.h) {
            return self.bounds().or(o.bounds());
        }
        let same = |a: &Option<Arc<Tile>>, b: &Option<Arc<Tile>>| match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        let mut r = Rect::EMPTY;
        for i in 0..self.tiles.len() {
            if !same(&self.tiles[i], &o.tiles[i]) {
                r = r.or(self.tile_rect(i));
            }
        }
        r
    }

    /// The very same tiles, not only tiles that look the same.
    pub fn is(&self, o: &Raster) -> bool {
        (self.w, self.h) == (o.w, o.h) && self.changed_from(o).is_empty()
    }

    /// Lets go of tiles that ended up with nothing visible in them.
    pub fn tidy(&mut self, area: Rect) {
        for i in self.tiles_in(area) {
            if self.tiles[i].as_ref().is_some_and(|t| t.iter().all(|p| p[3] == 0)) {
                self.tiles[i] = None;
            }
        }
    }

    /// The addresses of the tiles held, for adding up memory without counting a shared one twice.
    pub fn tile_ptrs(&self) -> impl Iterator<Item = usize> + '_ {
        self.tiles.iter().flatten().map(|t| Arc::as_ptr(t) as usize)
    }
}
