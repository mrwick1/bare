//! A picture drawn smaller than its source is drawn from the nearest pixels that the painter keeps at the drawn size, and the source goes.
//! The pixels on the canvas are the ones that drawing from the source gives.

use crate::canvas::{Canvas, IRect, blend};
use crate::layer::{Layer, Scaled};
use bare_html::dom::{Bitmap, Pixels};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Pixels with every alpha: opaque, clear and in between.
fn source(w: u32, h: u32) -> Vec<u32> {
    let mut s = 0x1234_5678u32;
    (0..w * h)
        .map(|_| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            match s >> 29 {
                0 => s & 0x00ff_ffff,
                1 | 2 => s & 0x00ff_ffff | 0x8000_0000,
                _ => s | 0xff00_0000,
            }
        })
        .collect()
}

/// A picture kept as its file, and how many times it decoded.
fn file(w: u32, h: u32) -> (Bitmap, Arc<AtomicUsize>) {
    let (px, made) = (source(w, h), Arc::new(AtomicUsize::new(0)));
    let seen = made.clone();
    ((w, h, Pixels::file(move || {
        seen.fetch_add(1, Ordering::Relaxed);
        px.clone().into()
    })), made)
}

fn plain(w: u32, h: u32) -> Bitmap {
    (w, h, source(w, h).into())
}

/// `Canvas::draw_image` as it was before the painter kept the pixels at the drawn size: each canvas pixel takes the source pixel at its middle.
fn old_draw(c: &mut Canvas, r: IRect, clip: IRect, (sw, sh, px): &Bitmap) {
    let vis = r.intersect(clip).intersect(c.bounds());
    let (dw, dh) = ((r.x1 - r.x0) as u64, (r.y1 - r.y0) as u64);
    let px = px.shared();
    if vis.is_empty() || dw == 0 || dh == 0 || px.len() != *sw as usize * *sh as usize {
        return;
    }
    let cols: Vec<u32> = (vis.x0..vis.x1).map(|x| ((((x - r.x0) as u64 * 2 + 1) * u64::from(*sw)) / (dw * 2)) as u32).collect();
    let w = c.width as usize;
    for y in vis.y0..vis.y1 {
        let sy = ((((y - r.y0) as u64 * 2 + 1) * u64::from(*sh)) / (dh * 2)) as usize;
        let src = &px[sy * *sw as usize..(sy + 1) * *sw as usize];
        let row = &mut c.pixels[y as usize * w + vis.x0 as usize..y as usize * w + vis.x1 as usize];
        for (d, &c) in row.iter_mut().zip(&cols) {
            let p = src[c as usize];
            *d = match p >> 24 {
                255 => p,
                0 => *d,
                a => blend(p, *d, a),
            };
        }
    }
}

fn backdrop(w: u32, h: u32) -> Canvas<'static> {
    Canvas::from_vec(w, h, source(w, h).into_iter().map(|p| p | 0xff00_0000).collect())
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> IRect {
    IRect { x0: x, y0: y, x1: x + w, y1: y + h }
}

#[test]
fn every_size_and_clip_gives_the_pixels_of_the_source() {
    // The source, the drawn size, where it is drawn, and the clip: down, up, 1:1, one pixel, odd sizes, a box that starts off the canvas,
    // a box that the clip cuts, a box that the canvas cuts, a flat one and a tall one.
    let cases = [
        ((200, 150), (20, 15), (5, 5), rect(0, 0, 100, 100)),
        ((200, 150), (37, 29), (3, 7), rect(0, 0, 100, 100)),
        ((200, 150), (1, 1), (9, 9), rect(0, 0, 100, 100)),
        ((200, 150), (199, 149), (0, 0), rect(0, 0, 100, 100)),
        ((200, 150), (200, 150), (-60, -40), rect(0, 0, 100, 100)),
        ((200, 150), (400, 300), (-100, -50), rect(0, 0, 100, 100)),
        ((20, 10), (60, 30), (4, 4), rect(0, 0, 100, 100)),
        ((20, 10), (20, 10), (4, 4), rect(0, 0, 100, 100)),
        ((200, 150), (60, 45), (10, 10), rect(25, 30, 20, 8)),
        ((200, 150), (60, 45), (80, 70), rect(0, 0, 100, 100)),
        ((300, 40), (100, 5), (0, 50), rect(0, 0, 100, 100)),
        ((40, 300), (4, 100), (50, 0), rect(0, 0, 100, 100)),
        ((200, 150), (120, 130), (2, 2), rect(0, 0, 100, 100)),
    ];
    for (n, ((sw, sh), (dw, dh), (x, y), clip)) in cases.into_iter().enumerate() {
        let r = rect(x, y, dw, dh);
        let mut want = backdrop(100, 100);
        old_draw(&mut want, r, clip, &plain(sw, sh));
        let (mut kept_as_file, mut as_vec) = (backdrop(100, 100), backdrop(100, 100));
        let (mut scaled, mut scaled_again) = (Scaled::default(), Scaled::default());
        kept_as_file.draw_image(r, clip, &file(sw, sh).0, &mut scaled);
        as_vec.draw_image(r, clip, &plain(sw, sh), &mut scaled_again);
        assert!(want.pixels == kept_as_file.pixels, "case {n}: a picture kept as its file");
        assert!(want.pixels == as_vec.pixels, "case {n}: a picture in a vector");
        // The same box drawn a second time, from what the painter kept.
        let mut second = backdrop(100, 100);
        let (bitmap, _) = file(sw, sh);
        second.draw_image(r, clip, &bitmap, &mut scaled);
        let mut third = backdrop(100, 100);
        third.draw_image(r, clip, &bitmap, &mut scaled);
        assert!(want.pixels == third.pixels, "case {n}: a second frame");
    }
}

#[test]
fn a_frame_that_draws_the_same_picture_again_decodes_nothing_and_the_source_goes() {
    let ((bitmap, made), mut scaled) = (file(200, 150), Scaled::default());
    let mut c = backdrop(100, 100);
    // Drawn smaller: the first frame decodes, keeps its copy and lets the source go.
    c.draw_image(rect(0, 0, 40, 30), c.bounds(), &bitmap, &mut scaled);
    assert_eq!((made.load(Ordering::Relaxed), bitmap.2.is_ready(), scaled.made), (1, false, 1));
    // More frames, and a scroll (the box moves, its size does not).
    for y in 0..10 {
        c.draw_image(rect(3, y, 40, 30), c.bounds(), &bitmap, &mut scaled);
    }
    assert_eq!((made.load(Ordering::Relaxed), bitmap.2.is_ready(), scaled.made), (1, false, 1));
    // Another drawn size decodes again. A box that changes size at each frame does not: the source stays then.
    for w in 41..61 {
        c.draw_image(rect(0, 0, w, 30), c.bounds(), &bitmap, &mut scaled);
    }
    assert_eq!((made.load(Ordering::Relaxed), scaled.made), (2, 21));
    bitmap.2.release();
}

#[test]
fn a_picture_drawn_at_its_size_or_larger_keeps_its_pixels_and_is_not_decoded_again() {
    for (dw, dh) in [(200, 150), (400, 300), (200, 151)] {
        let ((bitmap, made), mut scaled) = (file(200, 150), Scaled::default());
        let mut c = backdrop(500, 400);
        for _ in 0..3 {
            c.draw_image(rect(0, 0, dw, dh), c.bounds(), &bitmap, &mut scaled);
        }
        assert_eq!((made.load(Ordering::Relaxed), bitmap.2.is_ready(), scaled.made), (1, true, 0), "{dw}x{dh}");
        bitmap.2.release();
    }
}

#[test]
fn a_box_that_is_not_visible_decodes_nothing() {
    let ((bitmap, made), mut scaled) = (file(200, 150), Scaled::default());
    let mut c = backdrop(100, 100);
    c.draw_image(rect(0, 200, 40, 30), c.bounds(), &bitmap, &mut scaled);
    c.draw_image(rect(0, 0, 40, 30), rect(50, 50, 60, 60), &bitmap, &mut scaled);
    c.draw_image(rect(0, 0, 0, 30), c.bounds(), &bitmap, &mut scaled);
    assert_eq!(made.load(Ordering::Relaxed), 0);
}

#[test]
fn a_picture_whose_pixels_are_not_its_size_draws_nothing() {
    let mut c = backdrop(50, 50);
    let before = c.pixels.to_vec();
    let mut scaled = Scaled::default();
    for (dw, dh) in [(10, 10), (300, 300)] {
        c.draw_image(rect(0, 0, dw, dh), c.bounds(), &(20, 20, vec![0xff00_0000; 7].into()), &mut scaled);
        c.draw_image(rect(0, 0, dw, dh), c.bounds(), &(20, 20, Pixels::file(|| Arc::default())), &mut scaled);
    }
    assert!(c.pixels.to_vec() == before && scaled.made == 0);
}

#[test]
fn a_background_gives_the_same_pixels_from_a_file_and_lets_the_source_go() {
    let layer = |bitmap: Bitmap, tile: (u32, u32), color: u32| Layer { bitmap, tile, origin: (3, -2), repeat: (true, true), color };
    for tile in [(20, 15), (200, 150), (37, 11), (400, 300)] {
        for color in [0, 0xff10_2030] {
            let (mut want, mut got) = (backdrop(100, 100), backdrop(100, 100));
            let all = want.bounds();
            want.draw_layer(all, all, (0, 0), &layer(plain(200, 150), tile, color), &mut Scaled::default());
            let (bitmap, made) = file(200, 150);
            let mut scaled = Scaled::default();
            let l = layer(bitmap, tile, color);
            got.draw_layer(all, all, (0, 0), &l, &mut scaled);
            let mut next = backdrop(100, 100);
            next.draw_layer(all, all, (0, 0), &l, &mut scaled);
            assert!(want.pixels == got.pixels && want.pixels == next.pixels, "{tile:?} {color:x}");
            assert_eq!(made.load(Ordering::Relaxed), 1, "{tile:?}: the second frame decodes nothing");
            assert_eq!(l.bitmap.2.is_ready(), tile == (200, 150), "{tile:?}");
        }
    }
}
