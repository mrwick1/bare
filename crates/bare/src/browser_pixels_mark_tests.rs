//! A picture that takes the place of one of the same size (a canvas that a script redraws each frame, a video frame) changes only what
//! paint draws: layout does not run (`Mark::Pixels`). A picture of another size, the first one and a lost one lay the page out as before.

use crate::browser::*;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use bare_html::tree;
use bare_window::Control;
use std::time::Duration;

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

fn page(html: &str) -> Page {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.set_viewport(400.0, 300.0).unwrap();
    b.set_document_url("http://localhost/p").unwrap();
    Page::new(Source::Browser(Box::new(b.into())), (400, 300))
}

fn show(p: &mut Page) -> Vec<u32> {
    let mut out = vec![0; 400 * 300];
    assert!(bare_window::App::frame(p, &mut Control::default(), &mut out));
    out
}

fn task(p: &mut Page, js: &str) {
    p.browser().unwrap().run_script(&format!("setTimeout(function () {{ {js} }}, 0)")).unwrap();
    for _ in 0..1000 {
        if p.tick().0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the task did not run: {js}");
}

fn html(style: &str) -> String {
    let cards: String = (0..40).map(|i| format!("<div class=c>card {i}</div>")).collect();
    format!("<!doctype html><style>body {{ margin: 0 }} .c {{ height: 10px }} #t {{ display: block; {style} }}</style><canvas id=t width=50 height=50></canvas>{cards}")
}

const RED: &str = "var c = document.getElementById('t').getContext('2d'); c.fillStyle = '#f00'; c.fillRect(0, 0, 50, 50)";
const BLUE: &str = "var c = document.getElementById('t').getContext('2d'); c.fillStyle = '#00f'; c.fillRect(0, 0, 50, 50)";

/// A redraw at the size of the canvas: the new pixels show, and the page is not laid out again (no render, no kept layout).
fn redraw_keeps_the_layout(style: &str) {
    let html = html(style);
    let style = style.to_string();
    big(move || {
        let mut p = page(&html);
        p.browser().unwrap().run_script(RED).unwrap();
        p.touched();
        let before = show(&mut p);
        let (renders, kept) = (p.renders, p.kept);
        task(&mut p, BLUE);
        assert!(p.changed(), "{style}: the new pixels ask for a frame");
        let after = show(&mut p);
        assert!(after != before, "{style}: the new pixels do not show");
        assert!(after == p.paint_fresh().0, "{style}: the frame differs from a frame made from nothing");
        assert_eq!((p.renders, p.kept), (renders, kept), "{style}: a canvas redrawn at its size laid the page out");
    });
}

#[test]
fn a_canvas_redrawn_at_its_size_runs_no_layout_and_shows_the_new_pixels() {
    redraw_keeps_the_layout("");
}

#[test]
fn it_holds_with_object_fit_and_a_box_of_another_size() {
    redraw_keeps_the_layout("width: 120px; height: 80px; object-fit: cover; object-position: 10% 20%");
    redraw_keeps_the_layout("width: 30px; height: 70px; object-fit: contain");
}

#[test]
fn a_canvas_of_a_new_size_runs_layout() {
    big(|| {
        let mut p = page(&html(""));
        p.browser().unwrap().run_script(RED).unwrap();
        p.touched();
        show(&mut p);
        let (renders, kept) = (p.renders, p.kept);
        task(&mut p, "var t = document.getElementById('t'); t.width = 80; var c = t.getContext('2d'); c.fillStyle = '#00f'; c.fillRect(0, 0, 80, 50)");
        assert!(p.changed());
        let after = show(&mut p);
        assert!(p.renders + p.kept > renders + kept, "a canvas of a new size must lay the page out");
        assert!(after == p.paint_fresh().0);
        // The same size again after that one: no layout.
        let (renders, kept) = (p.renders, p.kept);
        task(&mut p, "var c = document.getElementById('t').getContext('2d'); c.fillStyle = '#0f0'; c.fillRect(0, 0, 80, 50)");
        assert!(p.changed());
        let again = show(&mut p);
        assert!(again != after && again == p.paint_fresh().0);
        assert_eq!((p.renders, p.kept), (renders, kept));
    });
}

#[test]
fn the_first_picture_of_a_canvas_shows() {
    big(|| {
        // No picture yet: the canvas has no bitmap until a script draws. The first draw is not a replacement (`Mark::Image`).
        let mut p = page(&html("width: auto"));
        let blank = show(&mut p);
        task(&mut p, RED);
        assert!(p.changed());
        let drawn = show(&mut p);
        assert!(drawn != blank && drawn == p.paint_fresh().0);
    });
}
