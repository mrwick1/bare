//! The Gaussian blur of `filter` and `backdrop-filter`, with the numbers of Chrome (Skia on the CPU).
//!
//! Three running sums across and three down take the place of the curve, so the cost does not depend on the deviation. Over 135 a sum of
//! three needs more than 32 bits: two longer ones take its place, as in Skia. Under 0.53 pixels nothing changes.

use std::f32::consts::PI;

/// What is past the edge of the pixels.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Edge {
    /// Nothing: a clear pixel.
    Clear,
    /// The pixels again, the other way round: `backdrop-filter`.
    Mirror,
}

/// The place in `0..n` that the place `i` shows.
fn mirror(i: isize, n: usize) -> usize {
    let k = i.rem_euclid(2 * n as isize) as usize;
    if k < n { k } else { 2 * n - 1 - k }
}

/// Blur the premultiplied pixels `map` of a picture `w` wide.
pub(crate) fn blur(map: &mut [u32], w: usize, sigma: f32, edge: Edge) {
    let window = window(sigma);
    if map.is_empty() || window < 2 {
        return;
    }
    let mut turned = vec![0; map.len()];
    let h = map.len() / w;
    // Each pass writes its rows as columns, so both read along the memory.
    let mut sums = Sums::new(window);
    sums.pass(map, w, &mut turned, h, edge);
    sums.pass(&turned, h, map, w, edge);
}

/// How many pixels one sum holds.
fn window(sigma: f32) -> usize {
    (sigma * 3.0 * (2.0 * PI).sqrt() / 4.0 + 0.5).floor() as usize
}

/// Rows that go through the sums together: with 4 lanes of 32 bits, the sums of the four channels are 12 vectors of a 16-register file.
const LANES: usize = 4;
/// One number for each row of a band.
type Plane = [u32; LANES];
/// The four channels of one pixel of each row of a band.
type Px = [Plane; 4];
const CLEAR: Px = [[0; LANES]; 4];

#[inline(always)]
fn add(a: Plane, b: Plane) -> Plane {
    [a[0].wrapping_add(b[0]), a[1].wrapping_add(b[1]), a[2].wrapping_add(b[2]), a[3].wrapping_add(b[3])]
}

#[inline(always)]
fn sub(a: Plane, b: Plane) -> Plane {
    [a[0].wrapping_sub(b[0]), a[1].wrapping_sub(b[1]), a[2].wrapping_sub(b[2]), a[3].wrapping_sub(b[3])]
}

/// The high half of the product with `part`: the byte that the sums give.
#[inline(always)]
fn high(a: Plane, part: u32) -> Plane {
    let one = |x: u32| (u64::from(x) * u64::from(part) >> 32) as u8 as u32;
    [one(a[0]), one(a[1]), one(a[2]), one(a[3])]
}

/// Channel `k` of each pixel.
#[inline(always)]
fn channel(p: Plane, k: u32) -> Plane {
    [p[0] >> k & 255, p[1] >> k & 255, p[2] >> k & 255, p[3] >> k & 255]
}

/// The pixels of the four channels.
#[inline(always)]
fn pack(c: &Px) -> Plane {
    let one = |l: usize| c[0][l] | c[1][l] << 8 | c[2][l] << 16 | c[3][l] << 24;
    [one(0), one(1), one(2), one(3)]
}

/// Two or three running sums, one after the other.
struct Sums {
    /// What each sum takes off again, one buffer after the other.
    held: Vec<Px>,
    /// The end of each buffer in `held`.
    ends: [usize; 3],
    /// How far the blur reaches.
    border: usize,
    /// `2^32` over the number of pixels in a sum of sums.
    part: u32,
    half: u32,
}

/// The sums of one band, and where each one is in its buffer.
#[derive(Clone, Copy)]
struct State {
    s0: Px,
    s1: Px,
    s2: Px,
    i: usize,
    j: usize,
}

impl Sums {
    fn new(window: usize) -> Sums {
        let (ends, border, all) = if window < 255 {
            let (n, even) = (window - 1, 1 - window % 2);
            ([n, 2 * n, 3 * n + even], if even == 1 { 3 * (window / 2) - 1 } else { 3 * (n / 2) }, window * window * (window + even))
        } else {
            let window = ((3 * window).div_ceil(2)).min(4104);
            ([window - 1, 2 * (window - 1), 2 * (window - 1)], window - 1, window * window)
        };
        Sums { held: vec![CLEAR; ends[2]], ends, border, part: ((1u64 << 32) as f64 / all as f64).round() as u32, half: (all as u32).div_ceil(2) }
    }

    /// Blur the rows of `from` (`w` wide) in bands of `LANES`. A band writes its columns into `to` (`h` high), each as `LANES` pixels next to each other.
    fn pass(&mut self, from: &[u32], w: usize, to: &mut [u32], h: usize, edge: Edge) {
        let none = if h % LANES == 0 { Vec::new() } else { vec![0; w] };
        for y0 in (0..h).step_by(LANES) {
            let n = LANES.min(h - y0);
            // The lanes past the last row look at a clear row.
            let rows: [&[u32]; LANES] = std::array::from_fn(|l| if l < n { &from[(y0 + l) * w..][..w] } else { &none[..] });
            if edge == Edge::Clear && rows.iter().all(|r| r.iter().all(|&p| p == 0)) {
                (0..w).for_each(|x| to[x * h + y0..][..n].fill(0));
                continue;
            }
            self.held.fill(CLEAR);
            // Three sums when the window is small, else two.
            if self.ends[2] > self.ends[1] { self.band::<true>(rows, to, h, (y0, n), edge) } else { self.band::<false>(rows, to, h, (y0, n), edge) }
        }
    }

    /// One band: the rows `rows` go into `to` as the columns `y0..y0 + n`. The row is the part before its pixels (`Mirror` only), its pixels and the part
    /// after them.
    fn band<const THREE: bool>(&mut self, rows: [&[u32]; LANES], to: &mut [u32], h: usize, (y0, n): (usize, usize), edge: Edge) {
        let [a, b, _] = self.ends;
        let (border, w) = (self.border as isize, rows[0].len());
        let rows: [&[u32]; LANES] = std::array::from_fn(|l| &rows[l][..w]);
        let (first, rest) = self.held.split_at_mut(a);
        let (second, third) = rest.split_at_mut(b - a);
        let mut run = Run { first, second, third, state: State { s0: CLEAR, s1: CLEAR, s2: [[self.half; LANES]; 4], i: 0, j: 0 }, part: self.part, half: self.half, to, h, y0, n, border };
        let inside = |at: isize| -> Plane {
            let x = at as usize;
            [rows[0][x], rows[1][x], rows[2][x], rows[3][x]]
        };
        let outside = |at: isize| -> Plane {
            let x = mirror(at, w);
            [rows[0][x], rows[1][x], rows[2][x], rows[3][x]]
        };
        if edge == Edge::Mirror {
            run.go::<THREE>(-border..0, outside);
        }
        run.go::<THREE>(0..w as isize, inside);
        if edge == Edge::Mirror {
            run.go::<THREE>(w as isize..w as isize + border, outside);
        } else {
            run.go::<THREE>(w as isize..w as isize + border, |_| [0; LANES]);
        }
    }
}

/// One band.
struct Run<'a> {
    first: &'a mut [Px],
    second: &'a mut [Px],
    third: &'a mut [Px],
    state: State,
    part: u32,
    half: u32,
    to: &'a mut [u32],
    h: usize,
    y0: usize,
    n: usize,
    border: isize,
}

impl Run<'_> {
    /// Take the pixels `src(at)` for each `at` in `places` into the sums. From `border` on, each step gives the pixels of a column.
    #[inline(always)]
    fn go<const THREE: bool>(&mut self, places: std::ops::Range<isize>, src: impl Fn(isize) -> Plane) {
        let warm = self.border.clamp(places.start, places.end);
        let mut st = self.state;
        for at in places.start..warm {
            self.step::<THREE>(&mut st, src(at));
        }
        for at in warm..places.end {
            let pixels = self.step::<THREE>(&mut st, src(at));
            let (to, n) = (&mut self.to[(at - self.border) as usize * self.h + self.y0..], self.n);
            if n == LANES { to[..LANES].copy_from_slice(&pixels) } else { to[..n].copy_from_slice(&pixels[..n]) }
        }
        self.state = st;
    }

    /// One pixel of each row into the sums; the pixels they give.
    /// Not inlined: in one body with the loops around it, the compiler does not make the sums vectors.
    #[inline(never)]
    fn step<const THREE: bool>(&mut self, st: &mut State, pixels: Plane) -> Plane {
        // For two sums `third` is empty: the compiler makes the sums scalar when it knows that, and vectors when it has to test it.
        let three = THREE || !self.third.is_empty();
        let p: Px = [channel(pixels, 0), channel(pixels, 8), channel(pixels, 16), channel(pixels, 24)];
        let (i, part) = (st.i, self.part);
        let (old0, old1) = (self.first[i], self.second[i]);
        let mut out = CLEAR;
        for k in 0..4 {
            st.s0[k] = add(st.s0[k], p[k]);
            st.s1[k] = add(st.s1[k], st.s0[k]);
            if three {
                st.s2[k] = add(st.s2[k], st.s1[k]);
                out[k] = high(st.s2[k], part);
                st.s2[k] = sub(st.s2[k], self.third[st.j][k]);
            } else {
                out[k] = high(add(st.s1[k], [self.half; LANES]), part);
            }
        }
        if three {
            self.third[st.j] = st.s1;
            st.j = if st.j + 1 == self.third.len() { 0 } else { st.j + 1 };
        }
        self.second[i] = st.s0;
        self.first[i] = p;
        for k in 0..4 {
            st.s1[k] = sub(st.s1[k], old1[k]);
            st.s0[k] = sub(st.s0[k], old0[k]);
        }
        st.i = if i + 1 == self.first.len() { 0 } else { i + 1 };
        pack(&out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A black box 60 pixels wide in the middle of the clear part of a row of Chrome 159, from 6 pixels before its shadow starts.
    #[test]
    fn a_blurred_edge_has_the_bytes_of_chrome() {
        let cases: [(f32, i32, &[u32]); 3] = [
            (10.0, 24, &[1, 1, 2, 3, 4, 6, 8, 11, 14, 17, 21, 25, 30, 36, 42, 49, 57, 65, 74, 83, 93, 102, 112, 122, 133, 143, 153, 162, 172, 181, 190, 198, 206, 213, 219, 225, 230, 234, 238, 241, 244, 247, 249, 251, 252, 253, 254, 254, 255]),
            (3.0, 8, &[1, 4, 10, 20, 35, 57, 83, 112, 143, 172, 198, 220, 235, 245, 251, 254, 255]),
            (1.0, 2, &[21, 85, 170, 234, 255]),
        ];
        for (sigma, before, want) in cases {
            let mut map: Vec<u32> = (0..160 * 160).map(|i| if (50..110).contains(&(i % 160)) && (50..110).contains(&(i / 160)) { 0xff00_0000 } else { 0 }).collect();
            blur(&mut map, 160, sigma, Edge::Clear);
            let got: Vec<u32> = (0..want.len()).map(|i| map[80 * 160 + 50 - before as usize + i] >> 24).collect();
            assert_eq!(got, want, "{sigma}");
        }
    }

    #[test]
    fn a_plain_picture_stays_with_a_mirror_at_its_edge() {
        for sigma in [1.0, 8.0, 60.0, 200.0] {
            let mut map = vec![0xff12_3456; 30 * 20];
            blur(&mut map, 30, sigma, Edge::Mirror);
            assert!(map.iter().all(|&p| p == 0xff12_3456), "{sigma}: {:08x}", map[0]);
        }
    }
}
