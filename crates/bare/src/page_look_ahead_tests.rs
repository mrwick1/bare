//! `Page::look_ahead`: a page that still waits for a file asks for the faces and the CSS pictures of its first frame.
use crate::browser_layout_damage_tests::{fresh, layouts};
use crate::browser_session::SessionConfig;
use crate::images_lazy_tests::eval;
use crate::page::Page;
use crate::resources::test_server::{serve, Reply, Server};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};

const LATO: &[u8] = include_bytes!("../../layout/tests/fonts/Lato-Regular-subset.ttf");
const LIMIT: Duration = Duration::from_secs(10);

/// The page `html` on a server that holds `/held*` until the flag is set. `/f*` is a face, `/s.css` is `css`, and nothing else is there.
fn run(html: &'static str, css: &'static str, f: impl FnOnce(&Server, &mut Page, &AtomicBool) + Send + 'static) {
    let go = move || {
        let open = Arc::new(AtomicBool::new(false));
        let o = open.clone();
        let s = serve(move |path| {
            let end = Instant::now() + LIMIT;
            while path.starts_with("/held") && !o.load(SeqCst) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(1));
            }
            match path {
                "/" => Reply::new(200, Some("text/html"), html),
                "/held.css" => Reply::new(200, Some("text/css"), css),
                _ if path.starts_with("/f") => Reply::new(200, Some("font/ttf"), LATO),
                _ => Reply::new(404, Some("text/plain"), "no"),
            }
        });
        let mut p = Page::open_cfg(SessionConfig::new(&s.url("/")), (400, 300)).unwrap();
        f(&s, &mut p, &open);
        open.store(true, SeqCst);
    };
    std::thread::Builder::new().stack_size(64 << 20).spawn(go).unwrap().join().unwrap();
}

/// Wait as a driver does (`settle`) until `done`.
fn until(p: &mut Page, what: &str, mut done: impl FnMut(&mut Page) -> bool) {
    let end = Instant::now() + LIMIT;
    while !done(p) {
        assert!(Instant::now() < end, "{what}");
        if !p.tick().0 && p.idle().is_err() {
            p.look_ahead();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Let the page load, then take its frame. It needed one layout, and it is the one of a new cascade.
fn finish(p: &mut Page, open: &AtomicBool) {
    open.store(true, SeqCst);
    until(p, "the page did not load", |p| p.browser().is_some() && eval(p, "document.readyState") == "complete");
    until(p, "the files did not come", |p| !p.images_pending() && !p.fonts_pending());
    let f = p.frame_now().expect("a frame").layout.fragments.clone();
    assert_eq!(layouts(p), 1);
    fresh(p);
    let new = p.browser().unwrap().render().expect("render");
    assert!(f == new.layout.fragments, "the frame is not the one of a new cascade");
}

#[test]
fn a_page_that_still_loads_asks_for_the_files_of_its_first_frame() {
    run(
        "<!doctype html><style>@font-face{font-family:A;src:url(/fa)} @font-face{font-family:B;src:url(/fb)} body{font:20px A;background:url(/p)} .b{display:none;font-family:B}</style><p>Wilfred<p class=b>x<script defer src=/held.js></script>",
        "",
        |s, p, open| {
            until(p, "the files wait for `load`", |_| s.hits("/fa") == 1 && s.hits("/p") == 1);
            assert_eq!(eval(p, "document.readyState"), "interactive");
            assert_eq!(layouts(p), 0, "a look is not a layout");
            finish(p, open);
            assert_eq!((s.hits("/fa"), s.hits("/fb"), s.hits("/p")), (1, 0, 1));
        },
    );
}

#[test]
fn a_change_after_the_look_is_in_the_first_frame() {
    run(
        "<!doctype html><style>@font-face{font-family:A;src:url(/fa)} @font-face{font-family:B;src:url(/fb)} body{font:20px A} .b{font:40px B}</style><p>Wilfred<script defer src=/held.js></script>",
        "",
        |s, p, open| {
            until(p, "the face waits for `load`", |_| s.hits("/fa") == 1);
            eval(p, "document.querySelector('p').className = 'b'; document.body.append('more'); 0");
            finish(p, open);
            assert_eq!((s.hits("/fa"), s.hits("/fb")), (1, 1));
        },
    );
}

#[test]
fn a_look_starts_no_transition_and_no_animation() {
    run(
        "<!doctype html><style>@font-face{font-family:A;src:url(/fa)} @keyframes k{from{margin-left:9px}} body{font:20px A} p{width:10px;transition:width 9s} i{animation:k 9s} .b{width:200px}</style><p>Wilfred<i>x</i><script defer src=/held.js></script><script>var ran = []; for (const e of ['transitionrun','animationstart']) addEventListener(e, () => ran.push(e))</script>",
        "",
        |s, p, open| {
            until(p, "the face waits for `load`", |_| s.hits("/fa") == 1);
            let t = Instant::now() + Duration::from_millis(60);
            until(p, "", |_| Instant::now() > t);
            assert_eq!(eval(p, "ran.join()"), "");
            // The page showed nothing yet, so this is its first style and not a change of it.
            eval(p, "document.querySelector('p').className = 'b'; 0");
            open.store(true, SeqCst);
            until(p, "the page did not load", |p| eval(p, "document.readyState") == "complete");
            assert_eq!(eval(p, "getComputedStyle(document.querySelector('p')).width"), "200px");
        },
    );
}

#[test]
fn a_page_without_its_sheet_asks_for_the_right_face_when_the_sheet_is_here() {
    run(
        "<!doctype html><style>@font-face{font-family:A;src:url(/fa)} @font-face{font-family:B;src:url(/fb)} body{font:20px A}</style><link rel=stylesheet href=/held.css><p>Wilfred",
        "body{font-family:B}",
        |s, p, open| {
            let t = Instant::now() + Duration::from_millis(100);
            until(p, "", |_| Instant::now() > t);
            assert_eq!((s.hits("/fa"), s.hits("/fb")), (0, 0), "the styles are not here yet");
            finish(p, open);
            assert_eq!((s.hits("/fa"), s.hits("/fb")), (0, 1));
        },
    );
}
