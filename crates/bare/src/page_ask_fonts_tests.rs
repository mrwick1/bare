//! A driver that waits for a page asks for the faces of its text before the first layout, so one layout is enough.
use crate::browser_layout_damage_tests::layouts;
use crate::browser_session::SessionConfig;
use crate::page::Page;
use crate::resources::test_server::{serve, Reply, Server};
use std::time::{Duration, Instant};

const LATO: &[u8] = include_bytes!("../../layout/tests/fonts/Lato-Regular-subset.ttf");

/// The page `html` on a server with the face `/f/WAIT/NAME` (it answers after WAIT ms), the picture `/p` and nothing else.
fn run(html: &'static str, f: impl FnOnce(&Server, &mut Page) + Send + 'static) {
    let go = move || {
        let s = serve(move |path| match path.strip_prefix("/f/") {
            Some(rest) => {
                std::thread::sleep(Duration::from_millis(rest.split('/').next().unwrap().parse().unwrap()));
                Reply::new(200, Some("font/ttf"), LATO)
            }
            None if path == "/" => Reply::new(200, Some("text/html"), html),
            None => Reply::new(404, Some("text/plain"), "no"),
        });
        let mut p = Page::open_cfg(SessionConfig::new(&s.url("/")), (400, 300)).unwrap();
        let _ = p.wait_load(Duration::from_secs(5));
        f(&s, &mut p);
    };
    std::thread::Builder::new().stack_size(64 << 20).spawn(go).unwrap().join().unwrap();
}

/// Wait as `shot` does, and call `look` after each look at the page.
fn quiet(p: &mut Page, mut look: impl FnMut(&mut Page)) {
    let end = Instant::now() + Duration::from_secs(10);
    let mut calm = 0;
    while calm < 3 {
        assert!(Instant::now() < end, "the page does not end its loads");
        let ran = p.tick().0;
        calm = if ran || p.images_pending() || p.fonts_pending() { 0 } else { calm + 1 };
        look(p);
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// The frame is the one of a new cascade and a new layout.
fn same_as_new(p: &mut Page) {
    let f = p.frame_now().expect("a frame").layout.fragments.clone();
    crate::browser_layout_damage_tests::fresh(p);
    let new = p.browser().unwrap().render().expect("render");
    assert!(f == new.layout.fragments, "the frame is not the one of a new cascade");
}

#[test]
fn a_page_with_faces_is_laid_out_once() {
    run(
        "<!doctype html><style>@font-face{font-family:A;src:url(/f/60/a)} @font-face{font-family:B;src:url(/f/90/b)} body{font:20px A} i::before{content:'ab';font-family:B}</style><p>Wilfred <i>x</i>",
        |s, p| {
            quiet(p, |_| ());
            assert_eq!(layouts(p), 1);
            assert_eq!((s.hits("/f/60/a"), s.hits("/f/90/b")), (1, 1));
            same_as_new(p);
        },
    );
}

#[test]
fn a_face_that_no_text_shows_is_not_asked_for() {
    run(
        "<!doctype html><style>@font-face{font-family:A;src:url(/f/0/a)} @font-face{font-family:B;src:url(/f/0/b)} @font-face{font-family:C;src:url(/f/0/c);unicode-range:U+400-4FF} @font-face{font-family:D;src:url(/f/0/d)}
        body{font:20px A,C} .b{font-family:B;display:none} .d{font-family:D}</style><p>Wilfred<p class=b>x<details><summary>s</summary><p class=d>x</details>",
        |s, p| {
            quiet(p, |_| ());
            assert_eq!(["a", "b", "c", "d"].map(|f| s.hits(&format!("/f/0/{f}"))), [1, 0, 0, 0]);
            assert_eq!(layouts(p), 1);
            same_as_new(p);
        },
    );
}

#[test]
fn a_css_picture_does_not_wait_for_the_faces() {
    run("<!doctype html><style>@font-face{font-family:A;src:url(/f/300/a)} body{font:20px A;background:url(/p)}</style><p>Wilfred", |s, p| {
        let mut early = false;
        quiet(p, |p| early |= p.frame.is_none() && s.hits("/p") == 1);
        assert!(early, "the picture is asked for before the first layout");
        assert_eq!(layouts(p), 1);
    });
}

#[test]
fn a_slow_face_does_not_hold_the_first_frame_for_long() {
    run("<!doctype html><style>@font-face{font-family:A;src:url(/f/1500/a)} body{font:20px A}</style><p>Wilfred", |_, p| {
        let mut before = false;
        quiet(p, |p| before |= p.frame.is_some() && p.fonts.pending());
        assert!(before, "a frame with the fallback face while the file is on its way");
        assert_eq!(layouts(p), 2);
        same_as_new(p);
    });
}

#[test]
fn a_reader_does_not_wait_for_the_faces() {
    run("<!doctype html><style>@font-face{font-family:A;src:url(/f/300/a)} body{font:20px A}</style><p>Wilfred", |_, p| {
        assert!(p.images_pending() || p.fonts_pending());
        assert!(p.frame.is_none());
        assert!(p.frame_now().is_some(), "a caller that needs the frame gets one");
        quiet(p, |_| ());
        same_as_new(p);
    });
}

#[test]
fn a_face_that_fails_leaves_the_fallback() {
    run("<!doctype html><style>@font-face{font-family:A;src:url(/none)} body{font:20px A}</style><p>Wilfred", |s, p| {
        quiet(p, |_| ());
        assert_eq!((s.hits("/none"), layouts(p)), (1, 1));
        same_as_new(p);
    });
}
