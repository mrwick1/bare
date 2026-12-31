//! The first frame of a page styles it once and lays it out once: also with `@font-face` rules, with an animation, and when a script reads after it.
//! A face that loads changes the layout, not the cascade.
use crate::browser_layout_damage_tests::layouts;
use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{serve, Reply, Server};
use std::time::Duration;

const LATO: &[u8] = include_bytes!("../../layout/tests/fonts/Lato-Regular-subset.ttf");

fn run(html: &'static str, f: impl FnOnce(&Server, &mut Page) + Send + 'static) {
    let go = move || {
        let s = serve(move |path| match path {
            "/" => Reply::new(200, Some("text/html"), html),
            "/l.ttf" => Reply::new(200, Some("font/ttf"), LATO),
            _ => Reply::new(404, Some("text/plain"), "no"),
        });
        let mut p = Page::open_cfg(SessionConfig::new(&s.url("/")), (400, 100)).unwrap();
        let _ = p.wait_load(Duration::from_secs(5));
        f(&s, &mut p);
    };
    std::thread::Builder::new().stack_size(64 << 20).spawn(go).unwrap().join().unwrap();
}

fn computes(p: &mut Page) -> u64 {
    p.browser().unwrap().computed_stats().computes
}

fn settle(p: &mut Page) {
    for _ in 0..800 {
        p.tick();
        if !p.fonts.pending() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the face did not end");
}

fn script(p: &mut Page, src: &str) -> String {
    let b = p.browser().unwrap();
    let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    b.it.display(v)
}

/// The frame is the one that a new cascade and a new layout give.
fn same_as_new(p: &mut Page) {
    let f = p.frame_now().expect("a frame").layout.fragments.clone();
    crate::browser_layout_damage_tests::fresh(p);
    let new = p.browser().unwrap().render().expect("render");
    assert!(f == new.layout.fragments, "the frame is not the one of a new cascade");
}

const FACE: &str = "<!doctype html><style>@font-face{font-family:L;src:url(l.ttf)} body{margin:0;font:20px L,sans-serif} b{display:block;width:10ch;height:2ex}</style><p>Wilfred<b>AVATAR</b>";

#[test]
fn a_page_with_a_face_is_styled_once_and_laid_out_once_for_each_set() {
    run(FACE, |s, p| {
        p.frame_now();
        assert_eq!((computes(p), layouts(p)), (1, 1), "the first frame");
        assert!(p.fonts.pending(), "the first layout asked for the face");
        settle(p);
        assert_eq!(s.hits("/l.ttf"), 1);
        let before = p.frame.as_ref().unwrap().layout.fragments.clone();
        p.frame_now();
        assert_eq!((computes(p), layouts(p)), (1, 2), "the frame with the face");
        assert!(before != p.frame.as_ref().unwrap().layout.fragments, "the face has other widths, and `ch` and `ex` follow");
        p.frame_now();
        assert_eq!((computes(p), layouts(p)), (1, 2), "nothing changed");
        same_as_new(p);
    });
}

const MOVES: &str = "<!doctype html><style>@keyframes k{from{width:10px}to{width:200px}} i{display:block;height:9px;animation:k 9s infinite} body{margin:0} p{height:20px}</style><i id=i></i><p id=p>text";

#[test]
fn a_page_with_an_animation_is_styled_once() {
    run(MOVES, |_, p| {
        p.frame_now();
        assert_eq!(computes(p), 1);
        same_as_new(p);
    });
}

#[test]
fn a_script_that_reads_after_the_frame_uses_its_cascade() {
    run(MOVES, |_, p| {
        p.frame_now();
        let one = computes(p);
        assert_eq!(script(p, "p.style.height = '33px'; p.offsetHeight"), "33");
        assert_eq!(script(p, "p.className = 'x'; p.append(document.createElement('i')); p.offsetHeight"), "33");
        assert_eq!(computes(p), one);
        same_as_new(p);
    });
}
