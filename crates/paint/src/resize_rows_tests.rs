//! `Halver` against the sum of each pixel on its own, and `resize_rows` against `resize`.
use crate::resize::{Halver, pre, resize, resize_rows};

fn noise(n: usize, solid: bool) -> Vec<u32> {
    let mut seed = 5u32;
    (0..n).map(|_| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed ^ seed >> 15 | if solid { 0xff00_0000 } else { 0 }
    }).collect()
}

/// The pixel `(x, y)` of half the picture: an even side takes 2 pixels, an odd one 3 with the middle one twice.
fn half(src: &[u32], (w, h): (usize, usize), x: usize, y: usize) -> u32 {
    let taps = |side: usize, at: usize| -> Vec<(usize, u32)> {
        match side {
            1 => vec![(0, 1)],
            s if s % 2 == 0 => vec![(2 * at, 1), (2 * at + 1, 1)],
            _ => vec![(2 * at, 1), (2 * at + 1, 2), (2 * at + 2, 1)],
        }
    };
    let (tx, ty) = (taps(w, x), taps(h, y));
    let all: u32 = tx.iter().flat_map(|a| ty.iter().map(move |b| a.1 * b.1)).sum();
    [0, 8, 16, 24].iter().fold(0, |out, &bit| {
        let sum: u32 = ty.iter().flat_map(|&(y, m)| tx.iter().map(move |&(x, k)| (x, y, m * k))).map(|(x, y, k)| (pre(src[y * w + x]) >> bit & 255) * k).sum();
        out | sum / all << bit
    })
}

#[test]
fn a_row_at_a_time_gives_the_same_half() {
    for size in [(1, 1), (1, 6), (1, 7), (6, 1), (7, 1), (2, 2), (3, 3), (4, 5), (5, 4), (40, 30), (41, 31), (33, 2)] {
        for solid in [true, false] {
            let src = noise(size.0 * size.1, solid);
            let mut h = Halver::new(size);
            src.chunks(size.0).for_each(|r| h.row(r, pre));
            let (w2, h2) = ((size.0 / 2).max(1), (size.1 / 2).max(1));
            let want: Vec<u32> = (0..w2 * h2).map(|i| half(&src, size, i % w2, i / w2)).collect();
            assert_eq!(h.out, want, "{size:?}");
        }
    }
}

#[test]
fn a_picture_from_its_rows_is_the_picture_from_its_pixels() {
    let mut made = 0;
    for s in [(40, 30), (41, 31), (100, 3), (3, 100), (64, 64), (65, 47)] {
        let src = noise(s.0 as usize * s.1 as usize, false);
        for d in [(1, 1), (5, 4), (10, 7), (20, 15), (21, 16), (30, 20), (40, 30), (90, 80)] {
            if let Some(px) = resize_rows(s, d, |each| {
                src.chunks(s.0 as usize).for_each(each);
                true
            }) {
                assert_eq!(px, resize(&src, s, d), "{s:?} {d:?}");
                made += 1;
            }
            assert!(resize_rows(s, d, |_| false).is_none());
        }
    }
    assert!(made > 10, "{made}");
}
