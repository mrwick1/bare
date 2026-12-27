//! `Canvas::fill_poly_rule` gives the same bytes as the first version (all the edges looked at for each row). `old_fill_poly_rule` is that version.
use crate::canvas::{Canvas, IRect};

fn old_fill_poly_rule(c: &mut Canvas, pts: &[(f32, f32)], evenodd: bool, color: u32, clip: IRect) {
    const SUB: usize = 8;
    let mut edges: Vec<(f32, f32, f32, f32, i32)> = Vec::new();
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for ct in pts.split(|p| p.0.is_nan()) {
        for (i, &(ax, ay)) in ct.iter().enumerate() {
            let (bx, by) = ct[(i + 1) % ct.len()];
            (x0, y0, x1, y1) = (x0.min(ax), y0.min(ay), x1.max(ax), y1.max(ay));
            if ay != by {
                edges.push(if ay < by { (ax, ay, bx, by, 1) } else { (bx, by, ax, ay, -1) });
            }
        }
    }
    let vis = IRect { x0: x0.floor() as i32, y0: y0.floor() as i32, x1: x1.ceil() as i32, y1: y1.ceil() as i32 }.intersect(clip).intersect(c.bounds());
    if vis.is_empty() || color >> 24 == 0 {
        return;
    }
    let mut cov = vec![0.0f32; (vis.x1 - vis.x0) as usize];
    let mut cross: Vec<(f32, i32)> = Vec::new();
    let mut near: Vec<&(f32, f32, f32, f32, i32)> = Vec::new();
    for y in vis.y0..vis.y1 {
        near.clear();
        near.extend(edges.iter().filter(|e| e.1 < (y + 1) as f32 && e.3 > y as f32));
        if near.is_empty() {
            continue;
        }
        cov.fill(0.0);
        for k in 0..SUB {
            let sy = y as f32 + (k as f32 + 0.5) / SUB as f32;
            cross.clear();
            cross.extend(near.iter().filter(|e| e.1 <= sy && sy < e.3).map(|e| (e.0 + (sy - e.1) * (e.2 - e.0) / (e.3 - e.1), e.4)));
            cross.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut wind = 0;
            for w in 0..cross.len() {
                wind += cross[w].1;
                if (if evenodd { wind & 1 == 0 } else { wind == 0 }) || w + 1 == cross.len() {
                    continue;
                }
                let (a, b) = ((cross[w].0 - vis.x0 as f32).clamp(0.0, cov.len() as f32), (cross[w + 1].0 - vis.x0 as f32).clamp(0.0, cov.len() as f32));
                let (ia, ib) = (a as usize, b as usize);
                if ia == ib {
                    let last = cov.len() - 1;
                    cov[ia.min(last)] += (b - a) / SUB as f32;
                } else {
                    cov[ia] += ((ia + 1) as f32 - a) / SUB as f32;
                    for c in &mut cov[ia + 1..ib] {
                        *c += 1.0 / SUB as f32;
                    }
                    if ib < cov.len() {
                        cov[ib] += (b - ib as f32) / SUB as f32;
                    }
                }
            }
        }
        for (i, &cv) in cov.iter().enumerate() {
            if cv > 0.0 {
                c.plot(vis.x0 + i as i32, y, color, cv.min(1.0));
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
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

/// A coordinate of one kind: 0 inside the canvas, 1 on the whole line of integers, 2 around the canvas (outside on each side), 3 huge, 4 all equal.
fn coord(rng: &mut Rng, kind: u32, size: f32) -> f32 {
    match kind {
        0 => rng.below(10_000) as f32 / 10_000.0 * size,
        1 => rng.below(size as u32 + 1) as f32,
        2 => rng.below(30_000) as f32 / 10_000.0 * size - size,
        3 => [1e30, -1e30, 3e9, -3e9, f32::MAX, f32::MIN, f32::INFINITY, f32::NEG_INFINITY, 1e7, 0.5][rng.below(10) as usize] * if rng.below(3) == 0 { 0.0 } else { 1.0 },
        _ => 7.0,
    }
}

fn check(w: u32, h: u32, pts: &[(f32, f32)], evenodd: bool, clip: IRect, label: &str) {
    let mut a = Canvas::new(w, h);
    let mut b = Canvas::new(w, h);
    // A background that is not white, so a missing pixel shows.
    a.fill(a.bounds(), 0xff20_4060);
    b.fill(b.bounds(), 0xff20_4060);
    old_fill_poly_rule(&mut a, pts, evenodd, 0xcc90_30a0, clip);
    b.fill_poly_rule(pts, evenodd, 0xcc90_30a0, clip);
    assert!(a.pixels[..] == b.pixels[..], "{label}: {w}x{h} evenodd {evenodd} {pts:?}");
}

#[test]
fn simple_shapes() {
    let full = IRect { x0: 0, y0: 0, x1: 40, y1: 30 };
    let rect = [(5.0, 4.0), (30.5, 4.0), (30.5, 20.25), (5.0, 20.25)];
    let tri = [(2.0, 2.0), (38.0, 10.0), (10.0, 28.0)];
    let star = [(20.0, 1.0), (30.0, 28.0), (2.0, 10.0), (38.0, 10.0), (10.0, 28.0)];
    // Two contours, a NaN apart, one inside the other: a hole.
    let ring = [(2.0, 2.0), (38.0, 2.0), (38.0, 28.0), (2.0, 28.0), (f32::NAN, 0.0), (10.0, 10.0), (10.0, 20.0), (30.0, 20.0), (30.0, 10.0)];
    for evenodd in [false, true] {
        for (i, p) in [&rect[..], &tri, &star, &ring, &[], &[(1.0, 1.0)], &[(1.0, 1.0), (9.0, 9.0)], &[(1.0, 5.0), (30.0, 5.0), (30.0, 5.0)]].iter().enumerate() {
            check(40, 30, p, evenodd, full, &format!("shape {i}"));
            check(40, 30, p, evenodd, IRect { x0: 8, y0: 6, x1: 25, y1: 17 }, &format!("clipped shape {i}"));
        }
    }
}

#[test]
fn random_polygons() {
    let mut rng = Rng(0xdead_beef_1234_5677);
    for round in 0..4000 {
        let (w, h) = (rng.below(60) + 1, rng.below(60) + 1);
        let n = rng.below(14) as usize + 1;
        let (kx, ky) = (rng.below(5), rng.below(5));
        // Most of them have sane coordinates; some have huge ones.
        let (kx, ky) = if round % 8 == 0 { (kx, ky) } else { (kx % 3, ky % 3) };
        let mut pts: Vec<(f32, f32)> = (0..n).map(|_| (coord(&mut rng, kx, w as f32), coord(&mut rng, ky, h as f32))).collect();
        // Horizontal edges and repeated points.
        if rng.below(3) == 0 && n > 1 {
            let i = rng.below(n as u32) as usize;
            pts[i].1 = pts[(i + 1) % n].1;
        }
        if rng.below(4) == 0 && n > 1 {
            pts[0] = pts[n - 1];
        }
        if rng.below(6) == 0 {
            pts.insert(rng.below(n as u32) as usize, (f32::NAN, f32::NAN));
        }
        if rng.below(30) == 0 {
            let i = rng.below(pts.len() as u32) as usize;
            pts[i].1 = f32::NAN;
        }
        let clip = if rng.below(3) == 0 {
            IRect { x0: rng.below(w) as i32, y0: rng.below(h) as i32, x1: rng.below(w) as i32 + 1, y1: rng.below(h) as i32 + 1 }
        } else {
            IRect { x0: -5, y0: -5, x1: w as i32 + 5, y1: h as i32 + 5 }
        };
        for evenodd in [false, true] {
            check(w, h, &pts, evenodd, clip, &format!("round {round}"));
        }
    }
}

/// Many edges: a chart line with a point on each pixel, and a random walk with long steps.
#[test]
fn long_paths() {
    let mut rng = Rng(42);
    for (w, h, n, step) in [(200u32, 60u32, 800usize, 8.0f32), (150, 150, 300, 400.0), (64, 64, 2000, 3.0)] {
        let mut pts = Vec::new();
        let (mut x, mut y) = (w as f32 / 2.0, h as f32 / 2.0);
        for _ in 0..n {
            x += (rng.below(2001) as f32 / 1000.0 - 1.0) * step;
            y += (rng.below(2001) as f32 / 1000.0 - 1.0) * step;
            pts.push((x, y));
        }
        for evenodd in [false, true] {
            check(w, h, &pts, evenodd, IRect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 }, "walk");
        }
    }
    // A zig-zag with exact ties: many crossings at the same x.
    let zig: Vec<(f32, f32)> = (0..400).map(|i| (if i % 2 == 0 { 3.0 } else { 90.0 }, i as f32 / 4.0)).collect();
    check(100, 100, &zig, false, IRect { x0: 0, y0: 0, x1: 100, y1: 100 }, "zig");
    check(100, 100, &zig, true, IRect { x0: 0, y0: 0, x1: 100, y1: 100 }, "zig");
}

/// Polygons with edges times rows around the limit where the new version starts to use its buckets.
#[test]
fn polygons_around_the_bucket_limit() {
    let mut rng = Rng(0x5151_7777_2222_9999);
    for round in 0..300 {
        let (w, h) = (rng.below(380) + 20, rng.below(380) + 20);
        let n = rng.below(380) as usize + 20;
        let (kx, ky) = if round % 10 == 0 { (rng.below(5), rng.below(5)) } else { (rng.below(3), rng.below(3)) };
        let mut pts: Vec<(f32, f32)> = (0..n).map(|_| (coord(&mut rng, kx, w as f32), coord(&mut rng, ky, h as f32))).collect();
        if rng.below(4) == 0 {
            pts.insert(rng.below(n as u32) as usize, (f32::NAN, f32::NAN));
        }
        for evenodd in [false, true] {
            check(w, h, &pts, evenodd, IRect { x0: -2, y0: -2, x1: w as i32 + 2, y1: h as i32 + 2 }, &format!("round {round}"));
        }
    }
}
