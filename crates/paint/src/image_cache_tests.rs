//! A picture drawn smaller than its source is drawn from a copy that the painter keeps at the drawn size, and the source goes.
//! The pixels on the canvas are the ones that drawing from the source gives (`main_draw`), for `sharp` and for the smooth scaling.

use crate::canvas::{Canvas, IRect, lay};
use crate::resize;
use crate::layer::{Layer, Scaled};
use bare_html::dom::{Bitmap, Pixels};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The list of kept pixels is global: the tests that read pictures kept as their file run one at a time.
pub(crate) fn alone() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner())
}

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
    ((w, h, Pixels::file(move |halved| {
            if halved > 0 {
                return Arc::default();
            }
        seen.fetch_add(1, Ordering::Relaxed);
        px.clone().into()
    })), made)
}

fn plain(w: u32, h: u32) -> Bitmap {
    (w, h, source(w, h).into())
}

/// `Canvas::draw_image` as it was before the painter kept the pictures at the drawn size (what main has): the source is read at each call. The
/// halved copy of a picture that is much smaller is made with `resize` at each call. `Axis::drawn` reads it, or the source when the box is
/// smaller by less than half: its weights depend on the place of the box on the canvas.
pub(crate) fn main_draw(c: &mut Canvas, r: IRect, clip: IRect, (bitmap, sharp, _): &crate::display::Picture) {
    let (sw, sh, px) = bitmap;
    let vis = r.intersect(clip).intersect(c.bounds());
    let (dw, dh) = ((r.x1 - r.x0) as u32, (r.y1 - r.y0) as u32);
    let own = (dw, dh) == (*sw, *sh);
    let px = px.shared();
    if vis.is_empty() || px.len() != *sw as usize * *sh as usize {
        return;
    }
    let (x0, y0) = ((vis.x0 - r.x0) as u32, (vis.y0 - r.y0) as u32);
    let (x1, y1) = (x0 + (vis.x1 - vis.x0) as u32, y0 + (vis.y1 - vis.y0) as u32);
    let w = c.width as usize;
    let rows = c.pixels[vis.y0 as usize * w..vis.y1 as usize * w].chunks_exact_mut(w).map(|row| &mut row[vis.x0 as usize..vis.x1 as usize]);
    if *sharp {
        let at = |i: u32, d: u32, s: u32| ((u64::from(i) * 2 + 1) * u64::from(s) / (u64::from(d) * 2)) as usize;
        let cols: Vec<usize> = (x0..x1).map(|x| at(x, dw, *sw)).collect();
        for (y, row) in (y0..y1).zip(rows) {
            let src = &px[at(y, dh, *sh) * *sw as usize..][..*sw as usize];
            lay(row, cols.iter().map(|&c| resize::pre(src[c])));
        }
    } else if own {
        for (y, row) in (y0..y1).zip(rows) {
            lay(row, px[y as usize * dw as usize + x0 as usize..].iter().map(|&p| resize::pre(p)));
        }
    } else {
        let level = resize::level_size((*sw, *sh), (dw, dh));
        let px = if level == (*sw, *sh) { px.iter().map(|&p| resize::pre(p)).collect() } else { resize::resize(&px, (*sw, *sh), level) };
        let whole = |s: u32| (0.0, f64::from(s));
        let (ax, ay) = (resize::Axis::drawn(level.0, whole(level.0), (r.x0 as f32, r.x1 as f32), (vis.x0, vis.x1), true), resize::Axis::drawn(level.1, whole(level.1), (r.y0 as f32, r.y1 as f32), (vis.y0, vis.y1), false));
        for (two, row) in ay.rows(&px, level.0 as usize).zip(rows) {
            lay(row, ax.row(two, &mut Vec::new(), |p| p).1);
        }
    }
}

fn backdrop(w: u32, h: u32) -> Canvas<'static> {
    Canvas::from_vec(w, h, source(w, h).into_iter().map(|p| p | 0xff00_0000).collect())
}

pub(crate) fn rect(x: i32, y: i32, w: i32, h: i32) -> IRect {
    IRect { x0: x, y0: y, x1: x + w, y1: y + h }
}

#[test]
fn every_size_and_clip_gives_the_pixels_of_the_source() {
    let _one = alone();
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
        for sharp in [true, false] {
            let r = rect(x, y, dw, dh);
            let mut want = backdrop(100, 100);
            main_draw(&mut want, r, clip, &(plain(sw, sh), sharp, (0.0, 0.0)));
            let (mut kept_as_file, mut as_vec) = (backdrop(100, 100), backdrop(100, 100));
            let (mut scaled, mut scaled_again) = (Scaled::default(), Scaled::default());
            kept_as_file.draw_image(r, clip, &(file(sw, sh).0, sharp, (0.0, 0.0)), &mut scaled);
            as_vec.draw_image(r, clip, &(plain(sw, sh), sharp, (0.0, 0.0)), &mut scaled_again);
            assert!(want.pixels == kept_as_file.pixels, "case {n} sharp {sharp}: a picture kept as its file");
            assert!(want.pixels == as_vec.pixels, "case {n} sharp {sharp}: a picture in a vector");
            // The same box drawn a second time, from what the painter kept.
            let mut second = backdrop(100, 100);
            let (bitmap, _) = file(sw, sh);
            let item = (bitmap, sharp, (0.0, 0.0));
            second.draw_image(r, clip, &item, &mut scaled);
            let mut third = backdrop(100, 100);
            third.draw_image(r, clip, &item, &mut scaled);
            assert!(want.pixels == third.pixels, "case {n} sharp {sharp}: a second frame");
        }
    }
}

#[test]
fn a_frame_that_draws_the_same_picture_again_decodes_nothing_and_the_source_goes() {
    let _one = alone();
    for sharp in [true, false] {
        let ((bitmap, made), mut scaled) = (file(200, 150), Scaled::default());
        let (item, mut c) = ((bitmap, sharp, (0.0, 0.0)), backdrop(100, 100));
        // Drawn smaller: the first frame decodes, keeps its copy and lets the source go.
        c.draw_image(rect(0, 0, 40, 30), c.bounds(), &item, &mut scaled);
        assert_eq!((made.load(Ordering::Relaxed), item.0.2.is_ready(), scaled.made), (1, false, 1), "sharp {sharp}");
        // More frames, and a scroll (the box moves, its size does not).
        for y in 0..10 {
            c.draw_image(rect(3, y, 40, 30), c.bounds(), &item, &mut scaled);
        }
        assert_eq!((made.load(Ordering::Relaxed), item.0.2.is_ready(), scaled.made), (1, false, 1), "sharp {sharp}");
        // Another drawn size decodes again. A box that changes size at each frame does not: one halved copy serves all sizes near it.
        for w in 41..61 {
            c.draw_image(rect(0, 0, w, 30), c.bounds(), &item, &mut scaled);
        }
        assert_eq!((made.load(Ordering::Relaxed), scaled.made), (2, if sharp { 21 } else { 2 }), "sharp {sharp}");
        item.0.2.release();
    }
}

#[test]
fn a_picture_drawn_at_its_size_or_larger_keeps_its_pixels_and_is_not_decoded_again() {
    let _one = alone();
    for (dw, dh) in [(200, 150), (400, 300), (200, 151)] {
        for sharp in [true, false] {
            let ((bitmap, made), mut scaled) = (file(200, 150), Scaled::default());
            let (item, mut c) = ((bitmap, sharp, (0.0, 0.0)), backdrop(500, 400));
            for _ in 0..3 {
                c.draw_image(rect(0, 0, dw, dh), c.bounds(), &item, &mut scaled);
            }
            assert_eq!((made.load(Ordering::Relaxed), item.0.2.is_ready(), scaled.made), (1, true, 0), "{dw}x{dh} sharp {sharp}");
            item.0.2.release();
        }
    }
}

#[test]
fn a_box_that_is_not_visible_decodes_nothing() {
    let _one = alone();
    for sharp in [true, false] {
        let ((bitmap, made), mut scaled) = (file(200, 150), Scaled::default());
        let (item, mut c) = ((bitmap, sharp, (0.0, 0.0)), backdrop(100, 100));
        c.draw_image(rect(0, 200, 40, 30), c.bounds(), &item, &mut scaled);
        c.draw_image(rect(0, 0, 40, 30), rect(50, 50, 60, 60), &item, &mut scaled);
        c.draw_image(rect(0, 0, 0, 30), c.bounds(), &item, &mut scaled);
        assert_eq!(made.load(Ordering::Relaxed), 0, "sharp {sharp}");
    }
}

#[test]
fn a_picture_whose_pixels_are_not_its_size_draws_nothing() {
    let _one = alone();
    let mut c = backdrop(50, 50);
    let before = c.pixels.to_vec();
    let mut scaled = Scaled::default();
    for ((dw, dh), sharp) in [((10, 10), true), ((300, 300), true), ((10, 10), false), ((300, 300), false)] {
        c.draw_image(rect(0, 0, dw, dh), c.bounds(), &((20, 20, vec![0xff00_0000; 7].into()), sharp, (0.0, 0.0)), &mut scaled);
        c.draw_image(rect(0, 0, dw, dh), c.bounds(), &((20, 20, Pixels::file(|_| Arc::default())), sharp, (0.0, 0.0)), &mut scaled);
    }
    assert!(c.pixels.to_vec() == before && scaled.made == 0);
}

#[test]
fn a_background_gives_the_same_pixels_from_a_file_and_lets_the_source_go() {
    let _one = alone();
    let layer = |bitmap: Bitmap, tile: (u32, u32), color: u32| Layer { bitmap, tile, origin: (3, -2), repeat: (true, true), color, part: None };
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

#[test]
fn a_picture_of_shapes_is_drawn_at_its_size_and_never_read_whole() {
    let _one = alone();
    // What draws: each call at a size, and the size.
    static SIZES: std::sync::Mutex<Vec<(u32, u32)>> = std::sync::Mutex::new(Vec::new());
    let draw = |_: &str, (w, h): (u32, u32), _: (f32, f32)| {
        SIZES.lock().unwrap().push((w, h));
        source(w, h)
    };
    let bitmap: Bitmap = (200, 150, Pixels::vector((200, 150), bare_html::dom::Own { w: 200.0, h: 150.0, ratio: 200.0 / 150.0 }, "".into(), draw));
    let mut scaled = Scaled::default();
    for sharp in [true, false] {
        let mut c = backdrop(100, 100);
        for y in 0..3 {
            c.draw_image(rect(0, y, 40, 30), c.bounds(), &(bitmap.clone(), sharp, (40.0, 30.0)), &mut scaled);
        }
        let mut want = backdrop(100, 100);
        for y in 0..3 {
            want.draw_image(rect(0, y, 40, 30), want.bounds(), &((40, 30, source(40, 30).into()), false, (40.0, 30.0)), &mut Scaled::default());
        }
        assert!(c.pixels == want.pixels, "sharp {sharp}");
    }
    // One drawing at the drawn size, kept for the frames after it. The picture is never made at its own size.
    assert_eq!(*SIZES.lock().unwrap(), [(40, 30)]);
}

#[test]
fn a_box_at_any_place_gives_the_pixels_of_main_also_after_it_moved() {
    let _one = alone();
    // The weights of a box smaller by less than half depend on its place on the canvas (tiles of 254 pixels, runs of 127): the canvas is wider
    // than a tile, and one picture moves over it frame after frame with one `Scaled`.
    let (sw, sh) = (600, 300);
    for ((dw, dh), sharp) in [((400, 250), false), ((599, 299), false), ((401, 151), false), ((400, 250), true), ((120, 60), false), ((120, 60), true)] {
        let ((bitmap, _), mut scaled) = (file(sw, sh), Scaled::default());
        let item = (bitmap, sharp, (0.0, 0.0));
        let clip = rect(0, 0, 700, 400);
        let mut places = vec![(0, 0), (1, 1), (-37, 5), (126, 127), (127, 128), (253, 3), (254, 255), (255, 0), (300, 100), (-250, -100), (400, 190)];
        places.extend((0..30).map(|i| (i * 17 - 40, i * 9)));
        for (x, y) in places {
            let r = rect(x, y, dw, dh);
            let (mut want, mut got) = (backdrop(700, 400), backdrop(700, 400));
            main_draw(&mut want, r, clip, &(plain(sw, sh), sharp, (0.0, 0.0)));
            got.draw_image(r, clip, &item, &mut scaled);
            assert!(want.pixels == got.pixels, "{dw}x{dh} sharp {sharp} at {x},{y}");
            // A clip that cuts the box in a place that is not a tile edge.
            let cut = rect(x + 5, y + 3, dw / 2 + 1, dh / 2 + 1);
            let (mut want, mut got) = (backdrop(700, 400), backdrop(700, 400));
            main_draw(&mut want, r, cut, &(plain(sw, sh), sharp, (0.0, 0.0)));
            got.draw_image(r, cut, &item, &mut scaled);
            assert!(want.pixels == got.pixels, "{dw}x{dh} sharp {sharp} at {x},{y} cut");
        }
        item.0.2.release();
    }
}
