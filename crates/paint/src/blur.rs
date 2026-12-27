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

fn channels(p: u32) -> [u32; 4] {
    p.to_le_bytes().map(u32::from)
}

/// Two or three running sums, one after the other.
struct Sums {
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

impl Sums {
    fn new(window: usize) -> Sums {
        let (ends, border, all) = if window < 255 {
            let (n, even) = (window - 1, 1 - window % 2);
            ([n, 2 * n, 3 * n + even], if even == 1 { 3 * (window / 2) - 1 } else { 3 * (n / 2) }, window * window * (window + even))
        } else {
            let window = ((3 * window).div_ceil(2)).min(4104);
            ([window - 1, 2 * (window - 1), 2 * (window - 1)], window - 1, window * window)
        };
        Sums { held: vec![[0; 4]; ends[2]], ends, border, part: ((1u64 << 32) as f64 / all as f64).round() as u64, half: (all as u32).div_ceil(2) }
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
                let p = channels(match edge {
                    Edge::Clear => row.get(at as usize).copied().unwrap_or(0),
                    Edge::Mirror => row[mirror(at, w)],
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
