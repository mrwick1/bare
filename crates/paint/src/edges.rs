//! Upright boxes with edges between two pixels, with the coverage that Chrome gets: a port of `antifilldot8` and `AntiFrameRect` of
//! `SkScan_Antihair.cpp`. The edges are in 1/256 px.
//!
//! Skia: Copyright 2011 Google Inc. Its BSD 3-clause license is `data/licenses/skia.txt`.

/// The left, top, right and bottom edge.
pub type Edges = [i32; 4];

/// A mask of `w` pixels in a row.
struct Mask<'a> {
    px: &'a mut [u8],
    w: usize,
}

impl Mask<'_> {
    /// Cover a box of pixels. What is there stays under it.
    fn put(&mut self, [x0, y0, x1, y1]: [i32; 4], a: i32) {
        let a = a.clamp(0, 255);
        let h = (self.px.len() / self.w) as i32;
        for y in y0.max(0)..y1.min(h) {
            for x in x0.max(0)..x1.min(self.w as i32) {
                let p = &mut self.px[y as usize * self.w + x as usize];
                *p = 255 - ((255 - *p as i32) * (255 - a) + 127).div_euclid(255) as u8;
            }
        }
    }

    /// `do_scanline`.
    fn row(&mut self, l: i32, y: i32, r: i32, a: i32) {
        let one = |k: i32| (a * k) >> 8;
        if l >> 8 == (r - 1) >> 8 {
            return self.put([l >> 8, y, (l >> 8) + 1, y + 1], one(r - l));
        }
        self.sides(l, r, [y, y + 1], one);
        self.put([(l + 255) >> 8, y, r >> 8, y + 1], a);
    }

    /// The columns that the left and the right edge cut. `a`: the coverage for a part of a pixel (of 256).
    fn sides(&mut self, l: i32, r: i32, [y0, y1]: [i32; 2], a: impl Fn(i32) -> i32) {
        if l & 255 != 0 {
            self.put([l >> 8, y0, (l >> 8) + 1, y1], a(256 - (l & 255)));
        }
        if r & 255 != 0 {
            self.put([r >> 8, y0, (r >> 8) + 1, y1], a(r & 255));
        }
    }

    /// `antifilldot8`.
    fn outer(&mut self, [l, t, r, b]: Edges, inside: bool) {
        if l >= r || t >= b {
            return;
        }
        let mut top = t >> 8;
        if top == (b - 1) >> 8 {
            return self.row(l, top, r, b - t - 1);
        }
        if t & 255 != 0 {
            self.row(l, top, r, 256 - (t & 255));
            top += 1;
        }
        let bottom = b >> 8;
        if l >> 8 == (r - 1) >> 8 {
            self.put([l >> 8, top, (l >> 8) + 1, bottom], r - l - 1);
        } else {
            self.sides(l, r, [top, bottom], |k| k);
            if inside {
                self.put([(l + 255) >> 8, top, r >> 8, bottom], 255);
            }
        }
        if b & 255 != 0 {
            self.row(l, bottom, r, b & 255);
        }
    }

    /// `inner_scanline`.
    fn inner_row(&mut self, l: i32, y: i32, r: i32, a: i32) {
        let both = |k: i32| a + k - (a * k + 127) / 255;
        if l >> 8 == (r - 1) >> 8 {
            let k = r - l;
            return self.put([l >> 8, y, (l >> 8) + 1, y + 1], both(k - (k >> 8)));
        }
        if l & 255 != 0 {
            self.put([l >> 8, y, (l >> 8) + 1, y + 1], both(l & 255));
        }
        self.put([(l + 255) >> 8, y, r >> 8, y + 1], a);
        if r & 255 != 0 {
            self.put([r >> 8, y, (r >> 8) + 1, y + 1], both(!r & 255));
        }
    }

    /// `innerstrokedot8`: the part of the line in the pixels that the hole cuts.
    fn inner(&mut self, [l, t, r, b]: Edges) {
        let mut top = t >> 8;
        if top == (b - 1) >> 8 {
            return self.inner_row(l, top, r, 256 - (b - t));
        }
        if t & 255 != 0 {
            self.inner_row(l, top, r, t & 255);
            top += 1;
        }
        let bottom = b >> 8;
        if l & 255 != 0 {
            self.put([l >> 8, top, (l >> 8) + 1, bottom], l & 255);
        }
        if r & 255 != 0 {
            self.put([r >> 8, top, (r >> 8) + 1, bottom], !r & 255);
        }
        if b & 255 != 0 {
            self.inner_row(l, bottom, r, !b & 255);
        }
    }
}

fn dot8(v: f32) -> i32 {
    (v * 256.0) as i32
}

/// Fill the box `[x0, y0, x1, y1]`.
pub fn fill(r: [f32; 4], px: &mut [u8], w: usize) {
    // By way of 16.16, as `antifillrect` goes.
    let edge = |v: f32| (((v * 65536.0) as i32).wrapping_add(128)) >> 8;
    Mask { px, w }.outer(r.map(edge), true);
}

/// Draw a line that is `(sx, sy)` wide along the sides of a box, with square corners.
pub fn frame([x0, y0, x1, y1]: [f32; 4], (sx, sy): (f32, f32), px: &mut [u8], w: usize) {
    let mut m = Mask { px, w };
    let (rx, ry) = (sx / 2.0, sy / 2.0);
    let mut o = [dot8(x0 - rx), dot8(y0 - ry), dot8(x1 + rx), dot8(y1 + ry)];
    let (rx, ry) = (sx - rx, sy - ry);
    let mut i = [dot8(x0 + rx), dot8(y0 + ry), dot8(x1 - rx), dot8(y1 - ry)];
    if sx < 1.0 || sy < 1.0 {
        // A line inside one pixel moves to the edge of the pixel.
        for k in 0..4 {
            let (a, b) = if k < 2 { (&mut o[k], &mut i[k]) } else { (&mut i[k], &mut o[k]) };
            if *a >> 8 == *b >> 8 {
                *b -= *a & 255;
                *a &= !255;
            }
        }
    }
    m.outer(o, false);
    let up = |v: i32| (v + 255) >> 8;
    let all = [up(o[0]), up(o[1]), o[2] >> 8, o[3] >> 8];
    if i[0] >= i[2] || i[1] >= i[3] {
        return m.put(all, 255);
    }
    let hole = [i[0] >> 8, i[1] >> 8, up(i[2]), up(i[3])];
    m.put([all[0], all[1], all[2], hole[1]], 255);
    m.put([all[0], hole[1], hole[0], hole[3]], 255);
    m.put([hole[2], hole[1], all[2], hole[3]], 255);
    m.put([all[0], hole[3], all[2], all[3]], 255);
    m.inner(i);
}
