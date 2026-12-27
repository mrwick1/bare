//! Frames that draw many pictures kept as their file. A frame does not lose what it uses, a repaint decodes nothing, and the pixels on the canvas
//! are the ones that drawing from the source pixels gives (`main_draw`). The list of kept pixels is global: these tests and those of
//! `image_cache_tests` run one at a time (`alone`).

use crate::canvas::Canvas;
use crate::image_cache_tests::{alone, main_draw, rect};
use crate::layer::Scaled;
use bare_html::dom::{Bitmap, Pixels};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The pixels of a picture, each different, with every alpha.
fn source(w: u32, h: u32, seed: u32) -> Vec<u32> {
    let mut s = seed.wrapping_mul(2_654_435_761) | 1;
    (0..w * h)
        .map(|_| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            match s >> 29 {
                0 => s & 0x00ff_ffff,
                1 => s & 0x00ff_ffff | 0x8000_0000,
                _ => s | 0xff00_0000,
            }
        })
        .collect()
}

/// A picture kept as its file, and how many times it decoded.
fn file(w: u32, h: u32, seed: u32) -> (Bitmap, Arc<AtomicUsize>) {
    let (px, made) = (source(w, h, seed), Arc::new(AtomicUsize::new(0)));
    let seen = made.clone();
    (
        (w, h, Pixels::file(move |halved| {
            if halved > 0 {
                return Arc::default();
            }
            seen.fetch_add(1, Ordering::Relaxed);
            px.clone().into()
        })),
        made,
    )
}

/// `n` pictures of `sw` by `sh`, drawn on top of each other at `dw` by `dh`: the results are bigger than the cache of scaled pictures (32 MiB).
fn stack(n: u32, (sw, sh): (u32, u32), (dw, dh): (i32, i32), sharp: bool) {
    let _one = alone();
    let pictures: Vec<_> = (0..n).map(|i| file(sw, sh, i)).collect();
    // The pictures are not drawn on a white page: the alpha of each one shows the ones under it. The canvas is the box.
    let mut want = Canvas::from_vec(dw as u32, dh as u32, vec![0xff80_8080; (dw * dh) as usize]);
    for i in 0..n {
        let all = want.bounds();
        main_draw(&mut want, rect(0, 0, dw, dh), all, &((sw, sh, source(sw, sh, i).into()), sharp, (0.0, 0.0)));
    }
    let mut scaled = Scaled::default();
    let mut first_frame_made = 0;
    for frame in 0..6 {
        scaled.next_frame();
        let mut c = Canvas::from_vec(dw as u32, dh as u32, vec![0xff80_8080; (dw * dh) as usize]);
        for (bitmap, _) in &pictures {
            c.draw_image(rect(0, 0, dw, dh), c.bounds(), &(bitmap.clone(), sharp, (0.0, 0.0)), &mut scaled);
        }
        assert!(c.pixels == want.pixels, "frame {frame}: the pixels of the source");
        if frame == 0 {
            first_frame_made = pictures.iter().map(|p| p.1.load(Ordering::Relaxed)).sum::<usize>();
        }
    }
    // Every picture decoded once, at the first frame, and no frame after it decoded one again.
    let decodes: Vec<usize> = pictures.iter().map(|p| p.1.load(Ordering::Relaxed)).collect();
    assert_eq!(decodes, vec![1; n as usize], "one decode of each picture in six frames");
    assert_eq!(first_frame_made, n as usize);
    for (bitmap, _) in &pictures {
        bitmap.2.release();
    }
}

#[test]
fn sixteen_pictures_in_one_box_decode_once_and_their_copies_fit_in_the_cache() {
    // 16 pictures of 1200 by 750, drawn at 1000 by 625: 2.5 MB each, 40 MB together. The cache holds 64 MiB.
    stack(16, (1200, 750), (1000, 625), true);
}

#[test]
fn pictures_whose_copies_do_not_fit_in_the_cache_decode_once_and_are_drawn_from_their_source() {
    // 24 pictures of 1000 by 1000, drawn at 900 by 900: 3.2 MB each, 78 MB together: 20 fit, 4 are drawn from the source (4 MB each).
    stack(24, (1000, 1000), (900, 900), true);
}

#[test]
fn sixteen_pictures_scaled_down_smoothly_decode_once_and_their_copies_fit_in_the_cache() {
    // 16 pictures of 1200 by 750 at 400 by 250: `resize` halves them, and the box of each is kept.
    stack(16, (1200, 750), (400, 250), false);
}

#[test]
fn pictures_that_are_drawn_at_their_own_size_are_not_copied() {
    stack(16, (1200, 750), (1200, 750), true);
    stack(16, (1200, 750), (1200, 750), false);
}

#[test]
fn a_frame_after_a_scroll_or_a_resize_drops_what_the_frames_before_it_used() {
    let _one = alone();
    // Pictures of 2000 by 1000 at 1500 by 1000 (6 MB each): ten of them fill the cache. The first ten are drawn in frame 1 and the next
    // ten in frame 2 (a scroll): the second frame needs the room that the first one used.
    let pictures: Vec<_> = (0..20).map(|i| file(2000, 1000, i)).collect();
    let mut scaled = Scaled::default();
    for (from, to) in [(0, 10), (10, 20), (0, 10)] {
        scaled.next_frame();
        let mut c = Canvas::from_vec(1500, 1000, vec![0xff00_0000; 1_500_000]);
        let mut want = Canvas::from_vec(1500, 1000, vec![0xff00_0000; 1_500_000]);
        for (i, (bitmap, _)) in pictures[from..to].iter().enumerate() {
            c.draw_image(rect(0, 0, 1500, 1000), c.bounds(), &(bitmap.clone(), true, (0.0, 0.0)), &mut scaled);
            let all = want.bounds();
            main_draw(&mut want, rect(0, 0, 1500, 1000), all, &((2000, 1000, source(2000, 1000, (from + i) as u32).into()), true, (0.0, 0.0)));
        }
        assert!(c.pixels == want.pixels, "frame of {from}..{to}");
    }
    // The pictures 0..10 decoded in frame 1. Frame 2 needed the room of their copies, so frame 3 may decode them again: no more than twice.
    for (_, made) in &pictures[..10] {
        assert!(made.load(Ordering::Relaxed) <= 2, "decodes of one picture over three frames");
    }
    for (bitmap, _) in &pictures {
        bitmap.2.release();
    }
}

#[test]
fn a_picture_that_the_page_dropped_is_not_held_by_the_cache() {
    let _one = alone();
    let (bitmap, made) = file(400, 300, 1);
    let mut scaled = Scaled::default();
    scaled.next_frame();
    let mut c = Canvas::from_vec(100, 100, vec![0xff00_0000; 10_000]);
    c.draw_image(rect(0, 0, 100, 75), c.bounds(), &(bitmap.clone(), true, (0.0, 0.0)), &mut scaled);
    assert_eq!(scaled.made, 1);
    // The closure of the picture owns its file in the page: here it owns `made`. The cache keeps the small copy, not the picture.
    assert_eq!(Arc::strong_count(&made), 2);
    drop(bitmap);
    assert_eq!(Arc::strong_count(&made), 1, "the file of a dropped picture goes, though the cache has its copy");
    // A later frame draws another picture: it gets its own copy.
    let (other, _) = file(400, 300, 2);
    scaled.next_frame();
    c.draw_image(rect(0, 0, 100, 75), c.bounds(), &(other.clone(), true, (0.0, 0.0)), &mut scaled);
    assert_eq!(scaled.made, 2);
    other.2.release();
}
