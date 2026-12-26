//! `Canvas::blur` gives the same bytes as the first version (a division for each channel of each pixel, one pixel at a time down a column).
//! `old_box3` and `old_blur` are that version.
use crate::canvas::{Canvas, IRect};

fn old_box3(line: &mut Vec<u32>, out: &mut Vec<u32>, h: usize) {
    let n = line.len();
    let width = (2 * h + 1) as u32;
    for _ in 0..3 {
        out.clear();
        let get = |i: isize| line[i.clamp(0, n as isize - 1) as usize];
        let mut sum = [0u32; 4];
        let add = |sum: &mut [u32; 4], p: u32, sign: bool| {
            for (k, s) in sum.iter_mut().enumerate() {
                let c = (p >> (8 * k)) & 0xff;
                *s = if sign { *s + c } else { *s - c };
            }
        };
        for i in -(h as isize)..=h as isize {
            add(&mut sum, get(i), true);
        }
        for i in 0..n as isize {
            out.push((0..4).fold(0, |p, k| p | ((sum[k] + width / 2) / width) << (8 * k)));
            add(&mut sum, get(i + h as isize + 1), true);
            add(&mut sum, get(i - h as isize), false);
        }
        std::mem::swap(line, out);
    }
}

fn old_blur(c: &mut Canvas, r: IRect, sigma: f32) {
    let r = r.intersect(c.bounds());
    let h = ((((1.0 + 4.0 * sigma * sigma).sqrt() - 1.0) / 2.0).round() as usize).min(1 << 16);
    if r.is_empty() || h == 0 {
        return;
    }
    let (w, stride) = ((r.x1 - r.x0) as usize, c.width as usize);
    let (mut line, mut out) = (Vec::new(), Vec::new());
    let px = &mut c.pixels[..];
    for y in r.y0..r.y1 {
        let at = y as usize * stride + r.x0 as usize;
        line.clear();
        line.extend_from_slice(&px[at..at + w]);
        old_box3(&mut line, &mut out, h);
        px[at..at + w].copy_from_slice(&line);
    }
    for x in r.x0..r.x1 {
        line.clear();
        line.extend((r.y0..r.y1).map(|y| px[y as usize * stride + x as usize]));
        old_box3(&mut line, &mut out, h);
        for (y, &p) in (r.y0..r.y1).zip(&line) {
            px[y as usize * stride + x as usize] = p;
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

/// A picture of one kind: 0 noise, 1 premultiplied extremes (each channel 0 or 255), 2 opaque noise, 3 transparent, 4 one color, 5 stripes.
fn picture(rng: &mut Rng, n: usize, kind: u32) -> Vec<u32> {
    (0..n)
        .map(|i| match kind {
            0 => rng.next(),
            1 => (0..4).fold(0, |p, k| p | (if rng.next() & 1 == 0 { 0 } else { 255 }) << (8 * k)),
            2 => rng.next() | 0xff00_0000,
            3 => rng.next() & 0x00ff_ffff,
            4 => 0xffff_ffff,
            _ => if i / 3 % 2 == 0 { 0 } else { 0xffff_ffff },
        })
        .collect()
}

fn check(w: u32, h: u32, pixels: Vec<u32>, r: IRect, sigma: f32) {
    let mut a = Canvas::from_vec(w, h, pixels.clone());
    let mut b = Canvas::from_vec(w, h, pixels);
    old_blur(&mut a, r, sigma);
    b.blur(r, sigma);
    assert_eq!(a.hash(), b.hash(), "{w}x{h} {r:?} sigma {sigma}");
    assert_eq!(a.pixels.into_vec(), b.pixels.into_vec(), "{w}x{h} {r:?} sigma {sigma}");
}

const SIGMAS: [f32; 17] = [0.0, 0.3, 0.8, 1.0, 1.5, 2.0, 4.0, 7.3, 20.0, 60.0, 126.0, 127.5, 130.0, 300.0, 2000.0, 2047.0, 2100.0];

#[test]
fn small_sizes_and_all_kinds() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for (w, h) in [(1, 1), (1, 2), (2, 1), (1, 17), (17, 1), (3, 3), (5, 7), (16, 16), (15, 33), (33, 15), (64, 3), (3, 64)] {
        for kind in 0..6 {
            let px = picture(&mut rng, (w * h) as usize, kind);
            for sigma in SIGMAS {
                check(w, h, px.clone(), IRect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 }, sigma);
            }
        }
    }
}

#[test]
fn random_sizes_and_boxes() {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    for _ in 0..120 {
        let (w, h) = (rng.next() % 90 + 1, rng.next() % 90 + 1);
        let kind = rng.next() % 6;
        let px = picture(&mut rng, (w * h) as usize, kind);
        // A box that may start or end outside the canvas.
        let (x0, y0) = (rng.next() as i32 % (w as i32 + 10) - 5, rng.next() as i32 % (h as i32 + 10) - 5);
        let r = IRect { x0, y0, x1: x0 + (rng.next() % 100) as i32, y1: y0 + (rng.next() % 100) as i32 };
        check(w, h, px, r, SIGMAS[rng.next() as usize % SIGMAS.len()]);
    }
}

#[test]
fn a_big_picture() {
    let mut rng = Rng(77);
    let (w, h) = (301, 257);
    let px = picture(&mut rng, (w * h) as usize, 0);
    for sigma in [1.0, 8.0, 33.0, 128.0, 500.0] {
        check(w, h, px.clone(), IRect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 }, sigma);
        check(w, h, px.clone(), IRect { x0: 13, y0: 5, x1: 250, y1: 200 }, sigma);
    }
}

#[test]
fn a_huge_sigma_is_cut() {
    let mut rng = Rng(5);
    let px = picture(&mut rng, 40 * 30, 0);
    for sigma in [1.0e5, 1.0e6, f32::MAX] {
        check(40, 30, px.clone(), IRect { x0: 0, y0: 0, x1: 40, y1: 30 }, sigma);
    }
}

/// The division by the width, done with a multiplication, gives the same quotient for each sum that can occur.
#[test]
fn the_reciprocal_is_exact() {
    // A sum is at most 255 * width + width / 2. The first width where the quotient could differ is on a multiple of the width, so each
    // multiple of the width and the value before it is checked, for each width that can occur (3 to 2^17 + 1).
    for width in (3..=(1u32 << 17) + 1).step_by(2) {
        let (m, s) = crate::canvas::reciprocal(width);
        let q = |x: u32| ((x as u64 * m as u64) >> s) as u32;
        for k in 0..=256u32 {
            let x = k * width;
            assert_eq!(q(x), k, "width {width} x {x}");
            if x > 0 {
                assert_eq!(q(x - 1), k - 1, "width {width} x {}", x - 1);
            }
        }
    }
    // And every sum, for each width up to 301.
    for width in (3..=301u32).step_by(2) {
        let (m, s) = crate::canvas::reciprocal(width);
        for x in 0..=255 * width + width / 2 {
            assert_eq!(((x as u64 * m as u64) >> s) as u32, x / width, "width {width} x {x}");
        }
    }
}

/// The division of the small widths, with 16-bit lanes, is exact for each 16-bit sum.
#[test]
fn the_small_reciprocal_is_exact() {
    for width in (3..=255u16).step_by(2) {
        let (m, l) = crate::canvas::small_reciprocal(width);
        for x in 0..=u16::MAX {
            let t = ((x as u32 * m as u32) >> 16) as u16;
            assert_eq!((t + ((x - t) >> 1)) >> (l - 1), x / width, "width {width} x {x}");
        }
    }
}
