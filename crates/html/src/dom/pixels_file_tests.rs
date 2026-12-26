//! `Pixels::file`: a picture kept as its file decodes at a read, and the decoded pixels are a bounded list.

use super::{KEPT, Pixels};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// The list of kept pixels is one for the process: the tests that read it run one at a time, and each starts with it empty.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn alone() -> std::sync::MutexGuard<'static, ()> {
    let g = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(Pixels::kept_bytes(), 0, "an earlier test left pixels");
    g
}

/// A picture of `n` words, all `v`, and the number of times that it was decoded.
fn picture(n: usize, v: u32) -> (Pixels, Arc<AtomicUsize>) {
    let made = Arc::new(AtomicUsize::new(0));
    let seen = made.clone();
    (
        Pixels::file(move || {
            seen.fetch_add(1, Ordering::Relaxed);
            vec![v; n].into()
        }),
        made,
    )
}

#[test]
fn a_read_decodes_once_and_the_next_read_finds_the_pixels() {
    let _g = alone();
    let (px, made) = picture(100, 7);
    assert!(!px.is_ready() && made.load(Ordering::Relaxed) == 0, "nothing is decoded before a read");
    let (a, b) = (px.shared(), px.clone().shared());
    assert_eq!((a.len(), a[99], Arc::ptr_eq(&a, &b), made.load(Ordering::Relaxed), px.is_ready()), (100, 7, true, 1, true));
    assert_eq!(Pixels::kept_bytes(), 400);
}

#[test]
fn release_lets_the_pixels_go_and_the_next_read_decodes_again() {
    let _g = alone();
    let (px, made) = picture(100, 7);
    let first = px.shared();
    px.release();
    assert_eq!((px.is_ready(), Pixels::kept_bytes()), (false, 0));
    // A reader that holds the pixels keeps them: they are shared, not borrowed.
    assert_eq!(first[0], 7);
    assert_eq!((px.shared()[5], made.load(Ordering::Relaxed)), (7, 2));
    // Pictures that are not kept as a file have nothing to release.
    let plain = Pixels::from(vec![1, 2, 3]);
    plain.release();
    assert_eq!((plain.is_ready(), plain.shared()[2]), (true, 3));
}

#[test]
fn the_pixels_read_longest_ago_go_first() {
    let _g = alone();
    let words = KEPT / 4 / 3 + 1;
    let (a, b, c) = (picture(words, 1), picture(words, 2), picture(words, 3));
    // Two fit, three do not.
    a.0.shared();
    b.0.shared();
    a.0.shared();
    c.0.shared();
    assert_eq!((a.0.is_ready(), b.0.is_ready(), c.0.is_ready()), (true, false, true));
    assert!(Pixels::kept_bytes() <= KEPT);
    // `b` was the one that went: it decodes again, and then `a` is the oldest.
    b.0.shared();
    assert_eq!((a.0.is_ready(), b.0.is_ready(), c.0.is_ready()), (false, true, true));
    assert_eq!((a.1.load(Ordering::Relaxed), b.1.load(Ordering::Relaxed), c.1.load(Ordering::Relaxed)), (1, 2, 1));
}

#[test]
fn an_offer_never_pushes_out_what_is_kept() {
    let _g = alone();
    let words = KEPT / 4 / 2 + 1;
    let (a, b) = (picture(words, 1), picture(words, 2));
    a.0.shared();
    // `b` does not fit beside `a`: its offer is dropped, and a read of `b` takes the place of `a` as before.
    b.0.offer(&vec![2; words].into());
    assert_eq!((a.0.is_ready(), b.0.is_ready()), (true, false));
    // A picture that has room takes the offer, and its first read decodes nothing.
    a.0.release();
    b.0.offer(&vec![2; words].into());
    assert_eq!((b.0.is_ready(), b.0.shared()[0], b.1.load(Ordering::Relaxed)), (true, 2, 0));
}

#[test]
fn a_picture_that_goes_gives_its_pixels_back() {
    let _g = alone();
    let (px, _) = picture(1000, 1);
    px.shared();
    let clone = px.clone();
    drop(px);
    assert_eq!(Pixels::kept_bytes(), 4000);
    drop(clone);
    assert_eq!(Pixels::kept_bytes(), 0);
}

#[test]
fn the_list_holds_its_bound_for_200_pictures_and_every_read_is_right() {
    let _g = alone();
    // 200 pictures of 1 MiB each: 200 MiB of pixels, and the bound is 64 MiB.
    let words = (1 << 20) / 4;
    let all: Vec<_> = (0..200u32).map(|v| picture(words, v)).collect();
    for round in 0..2 {
        for (v, (px, _)) in all.iter().enumerate() {
            let pixels = px.shared();
            assert_eq!((pixels.len(), pixels[words - 1]), (words, v as u32), "round {round}");
            assert!(Pixels::kept_bytes() <= KEPT);
        }
    }
    // The oldest 64 stay: in order of the reads, the last ones.
    assert_eq!(Pixels::kept_bytes(), KEPT);
    assert!(all[199].0.is_ready() && all[136].0.is_ready() && !all[135].0.is_ready());
    // Each picture decoded once for each round: nothing decodes between two reads of a kept one.
    assert!(all.iter().all(|(_, made)| made.load(Ordering::Relaxed) == 2));
    drop(all);
    assert_eq!(Pixels::kept_bytes(), 0);
}

#[test]
fn a_picture_over_the_bound_is_read_and_not_kept() {
    let _g = alone();
    let (px, made) = picture(KEPT / 4 + 1, 9);
    assert_eq!(px.shared()[0], 9);
    assert_eq!((px.is_ready(), Pixels::kept_bytes()), (false, 0));
    px.shared();
    assert_eq!(made.load(Ordering::Relaxed), 2);
}
