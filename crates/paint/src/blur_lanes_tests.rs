//! `blur` gives the same bytes as the first version of the blur of Chrome (one row at a time, a test of the edge for each pixel).
//! `old_blur` is that version, as it was before the rows went in lanes.
use crate::blur::{Edge, blur};
use std::f32::consts::PI;

/// The place in `0..n` that the place `i` shows.
fn old_mirror(i: isize, n: usize) -> usize {
    let k = i.rem_euclid(2 * n as isize) as usize;
    if k < n { k } else { 2 * n - 1 - k }
}

/// Blur the premultiplied pixels `map` of a picture `w` wide.
fn old_blur(map: &mut [u32], w: usize, sigma: f32, edge: Edge) {
    let window = old_window(sigma);
    if map.is_empty() || window < 2 {
        return;
    }
    let mut turned = vec![0; map.len()];
    let h = map.len() / w;
    // Each pass writes its rows as columns, so both read along the memory.
    let mut sums = OldSums::new(window);
    sums.pass(map, w, &mut turned, h, edge);
    sums.pass(&turned, h, map, w, edge);
}

/// How many pixels one sum holds.
fn old_window(sigma: f32) -> usize {
    (sigma * 3.0 * (2.0 * PI).sqrt() / 4.0 + 0.5).floor() as usize
}

fn old_channels(p: u32) -> [u32; 4] {
    p.to_le_bytes().map(u32::from)
}

/// Two or three running sums, one after the other.
struct OldSums {
    /// What each sum takes off again, one buffer after the other.
    held: Vec<[u32; 4]>,
    /// The end of each buffer in `held`.
    ends: [usize; 3],
    /// How far the blur reaches.
    border: usize,
    /// `2^32` over the number of pixels in a sum of sums.
    part: u64,
    half: u32,
}

impl OldSums {
    fn new(window: usize) -> OldSums {
        let (ends, border, all) = if window < 255 {
            let (n, even) = (window - 1, 1 - window % 2);
            ([n, 2 * n, 3 * n + even], if even == 1 { 3 * (window / 2) - 1 } else { 3 * (n / 2) }, window * window * (window + even))
        } else {
            let window = ((3 * window).div_ceil(2)).min(4104);
            ([window - 1, 2 * (window - 1), 2 * (window - 1)], window - 1, window * window)
        };
        OldSums { held: vec![[0; 4]; ends[2]], ends, border, part: ((1u64 << 32) as f64 / all as f64).round() as u64, half: (all as u32).div_ceil(2) }
    }

    fn pass(&mut self, from: &[u32], w: usize, to: &mut [u32], h: usize, edge: Edge) {
        let [a, b, c] = self.ends;
        let (border, half, part) = (self.border, self.half, self.part);
        for (y, row) in from.chunks_exact(w).enumerate() {
            if edge == Edge::Clear && row.iter().all(|&p| p == 0) {
                (0..w).for_each(|x| to[x * h + y] = 0);
                continue;
            }
            self.held.fill([0; 4]);
            let (first, rest) = self.held.split_at_mut(a);
            let (second, third) = rest.split_at_mut(b - a);
            let (mut i, mut j) = (0, 0);
            let (mut s0, mut s1, mut s2) = ([0u32; 4], [0u32; 4], [half; 4]);
            let start = if edge == Edge::Clear { 0 } else { -(border as isize) };
            for at in start..(w + border) as isize {
                let p = old_channels(match edge {
                    Edge::Clear => row.get(at as usize).copied().unwrap_or(0),
                    Edge::Mirror => row[old_mirror(at, w)],
                });
                let (old0, old1) = (first[i], second[i]);
                for k in 0..4 {
                    s0[k] = s0[k].wrapping_add(p[k]);
                    s1[k] = s1[k].wrapping_add(s0[k]);
                }
                let mut out = [0u8; 4];
                if c > b {
                    let old2 = third[j];
                    for k in 0..4 {
                        s2[k] = s2[k].wrapping_add(s1[k]);
                        out[k] = (u64::from(s2[k]) * part >> 32) as u8;
                        s2[k] = s2[k].wrapping_sub(old2[k]);
                    }
                    third[j] = s1;
                    j = if j + 1 == third.len() { 0 } else { j + 1 };
                } else {
                    for k in 0..4 {
                        out[k] = (u64::from(s1[k].wrapping_add(half)) * part >> 32) as u8;
                    }
                }
                second[i] = s0;
                first[i] = p;
                for k in 0..4 {
                    s1[k] = s1[k].wrapping_sub(old1[k]);
                    s0[k] = s0[k].wrapping_sub(old0[k]);
                }
                i = if i + 1 == a { 0 } else { i + 1 };
                if at >= border as isize {
                    to[(at as usize - border) * h + y] = u32::from_le_bytes(out);
                }
            }
        }
    }
}


struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
}

/// A picture of one kind: 0 noise, 1 each channel 0 or 255, 2 opaque noise, 3 clear with a few spots, 4 one color, 5 stripes, 6 rows that are clear or noise,
/// 7 one noisy pixel in a clear picture.
fn picture(rng: &mut Rng, w: usize, h: usize, kind: u32) -> Vec<u32> {
    (0..w * h)
        .map(|i| match kind {
            0 => rng.next(),
            1 => (0..4).fold(0, |p, k| p | (if rng.next() & 1 == 0 { 0 } else { 255 }) << (8 * k)),
            2 => rng.next() | 0xff00_0000,
            3 => if rng.next() % 50 == 0 { rng.next() } else { 0 },
            4 => 0xffff_ffff,
            5 => if i / 3 % 2 == 0 { 0 } else { 0xffff_ffff },
            6 => if (i / w) % 3 == 1 { 0 } else { rng.next() },
            _ => if i == (w * h) / 2 + w / 3 { 0xffff_ffff } else { 0 },
        })
        .collect()
}

/// The deviation that gives a sum of `window` pixels, and the ones next to it.
fn sigma_of(window: usize) -> f32 {
    window as f32 * 4.0 / (3.0 * (2.0 * PI).sqrt())
}

fn check(w: usize, h: usize, map: &[u32], sigma: f32, edge: Edge) {
    let (mut a, mut b) = (map.to_vec(), map.to_vec());
    old_blur(&mut a, w, sigma, edge);
    blur(&mut b, w, sigma, edge);
    assert!(a == b, "{w}x{h} sigma {sigma} {}", if edge == Edge::Clear { "clear" } else { "mirror" });
}

const SIGMAS: [f32; 14] = [0.0, 0.5, 0.8, 1.0, 1.7, 3.0, 8.0, 20.0, 60.0, 134.0, 135.0, 400.0, 3000.0, 20000.0];

#[test]
fn small_sizes_all_kinds() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for (w, h) in [(1, 1), (1, 2), (2, 1), (1, 17), (17, 1), (3, 3), (5, 7), (7, 5), (8, 8), (9, 9), (16, 16), (15, 33), (33, 15), (64, 3), (3, 64), (13, 8), (8, 13)] {
        for kind in 0..8 {
            let map = picture(&mut rng, w, h, kind);
            for sigma in SIGMAS {
                for edge in [Edge::Clear, Edge::Mirror] {
                    check(w, h, &map, sigma, edge);
                }
            }
        }
    }
}

/// The windows around 2 (the least), 254, 255 and 256 (where the second kind of sums starts), and some more.
#[test]
fn the_windows_at_the_limits() {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    for window in [1, 2, 3, 4, 5, 6, 7, 100, 253, 254, 255, 256, 257, 300, 380, 381, 382, 383, 1000, 2736, 2737, 2738] {
        for (w, h) in [(1, 9), (20, 11), (97, 17), (301, 10)] {
            let map = picture(&mut rng, w, h, window as u32 % 3);
            for sigma in [sigma_of(window) - 0.003, sigma_of(window), sigma_of(window) + 0.003] {
                for edge in [Edge::Clear, Edge::Mirror] {
                    check(w, h, &map, sigma, edge);
                }
            }
        }
    }
}

#[test]
fn random_sizes() {
    let mut rng = Rng(77);
    for _ in 0..300 {
        let (w, h) = (rng.next() as usize % 70 + 1, rng.next() as usize % 70 + 1);
        let kind = rng.next() % 8;
        let map = picture(&mut rng, w, h, kind);
        let sigma = [0.7, 1.0, 2.5, 5.0, 12.0, 37.0, 140.0, 300.0][rng.next() as usize % 8] * (0.5 + (rng.next() % 100) as f32 / 100.0);
        check(w, h, &map, sigma, if rng.next() & 1 == 0 { Edge::Clear } else { Edge::Mirror });
    }
}

#[test]
fn a_big_picture() {
    let mut rng = Rng(5);
    for (w, h) in [(301, 257), (256, 256), (255, 9), (1000, 33)] {
        let map = picture(&mut rng, w, h, 0);
        let spots = picture(&mut rng, w, h, 6);
        for sigma in [1.0, 4.0, 8.0, 33.0, 128.0, 135.0, 500.0] {
            for edge in [Edge::Clear, Edge::Mirror] {
                check(w, h, &map, sigma, edge);
                check(w, h, &spots, sigma, edge);
            }
        }
    }
}

#[test]
fn an_empty_map_stays() {
    let mut map: Vec<u32> = Vec::new();
    blur(&mut map, 4, 5.0, Edge::Clear);
    assert!(map.is_empty());
}

/// `Canvas::blur` of a box that starts or ends outside the canvas gives the bytes of the old blur of the pixels inside.
#[test]
fn a_box_outside_the_canvas() {
    use crate::canvas::{Canvas, IRect};
    let mut rng = Rng(99);
    for _ in 0..80 {
        let (w, h) = (rng.next() % 60 + 1, rng.next() % 60 + 1);
        let kind = rng.next() % 8;
        let map = picture(&mut rng, w as usize, h as usize, kind);
        let (x0, y0) = (rng.next() as i32 % (w as i32 + 20) - 10, rng.next() as i32 % (h as i32 + 20) - 10);
        let r = IRect { x0, y0, x1: x0 + (rng.next() % 80) as i32, y1: y0 + (rng.next() % 80) as i32 };
        let sigma = [0.8, 2.0, 5.0, 30.0, 140.0, 300.0][rng.next() as usize % 6];
        let mut canvas = Canvas::from_vec(w, h, map.clone());
        canvas.blur(r, sigma);
        let inside = r.intersect(canvas_bounds(w, h));
        let mut want = map.clone();
        if !inside.is_empty() {
            let bw = (inside.x1 - inside.x0) as usize;
            let mut part: Vec<u32> = (inside.y0..inside.y1).flat_map(|y| map[(y * w as i32 + inside.x0) as usize..][..bw].to_vec()).collect();
            old_blur(&mut part, bw, sigma, Edge::Mirror);
            for (row, y) in part.chunks_exact(bw).zip(inside.y0..) {
                want[(y * w as i32 + inside.x0) as usize..][..bw].copy_from_slice(row);
            }
        }
        assert!(canvas.pixels.into_vec() == want, "{w}x{h} {r:?} sigma {sigma}");
    }
}

fn canvas_bounds(w: u32, h: u32) -> crate::canvas::IRect {
    crate::canvas::IRect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 }
}
