//! A part of an `<svg>` that moves (a style, an attribute, an animation) changes only what paint draws: layout does not run. A change of the
//! size of the `<svg>` itself lays the page out.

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

const PAGE: &str = "<!doctype html><style>body { margin: 0 } svg { display: block } .big { r: 30px; stroke-width: 9 } #w { width: 60px; height: 40px }
@keyframes turn { to { transform: rotate(360deg) } } @keyframes fat { to { stroke-width: 12px; width: 70px } }</style>
<svg id=s viewBox='0 0 100 100' width=100 height=100 fill=green><g id=g><circle id=c cx=50 cy=50 r=20 stroke=red /><rect id=r x=5 y=5 width=20 height=10 /></g></svg><p id=p>text</p>";

/// Run `js` on the page: how many layouts the next frame needs. The frame must be the one of a page that is made from nothing.
fn layouts(p: &mut Page, js: &str) -> u64 {
    let before = show(p);
    let n = p.renders + p.kept;
    task(p, js);
    let after = show(p);
    assert!(after != before, "the change does not show: {js}");
    assert!(after == p.paint_fresh().0, "the frame differs from a frame made from nothing: {js}");
    (p.renders + p.kept - n) as u64
}

#[test]
fn a_change_inside_a_drawing_runs_no_layout() {
    big(|| {
        let mut p = page(PAGE);
        show(&mut p);
        for js in [
            "c.setAttribute('r', 25)",
            "c.setAttribute('class', 'big')",
            "c.style.transform = 'translate(9px, 3px)'",
            "r.setAttribute('style', 'width: 40px; fill: blue')",
            "r.setAttribute('width', 33); r.removeAttribute('style')",
            "g.setAttribute('transform', 'rotate(20)')",
            "g.style.display = 'none'",
            "g.style.display = ''; c.removeAttribute('class')",
        ] {
            assert_eq!(layouts(&mut p, js), 0, "{js}");
        }
    });
}

#[test]
fn a_change_of_the_size_of_the_drawing_lays_the_page_out() {
    big(|| {
        let mut p = page(PAGE);
        show(&mut p);
        for js in ["s.setAttribute('height', 50)", "s.style.height = '70px'", "s.setAttribute('class', 'x'); s.id = 'w'"] {
            assert!(layouts(&mut p, js) > 0, "{js}");
        }
    });
}

/// What a script reads while the parts move: the box of a part, and the page below. Each read must be the one of a new layout.
#[test]
fn reads_between_the_changes_are_right() {
    big(|| {
        let mut p = page(PAGE);
        task(&mut p, "var out = [], q = document.getElementById('p'); function read(e) { var b = e.getBoundingClientRect(); return [b.left, b.top, b.width, b.height].map(Math.round).join() }
            out.push(read(r), read(q));
            r.setAttribute('x', 15); out.push(read(r), read(q));
            r.setAttribute('width', 50); out.push(read(r), read(q));
            r.style.width = '10px'; out.push(read(r));
            s.setAttribute('height', 200); out.push(read(q));
            s.setAttribute('height', 100); c.setAttribute('r', 10); out.push(read(c), read(q));
            document.title = out.join(' ')");
        assert_eq!(p.title(), "5,5,20,10 0,116,400,22 15,5,20,10 0,116,400,22 15,5,50,10 0,116,400,22 15,5,10,10 0,216,400,22 40,40,20,20 0,116,400,22");
    });
}

/// An animation of a part, and one that turns the `<svg>` itself (a spinner): each frame is right, and a part lays nothing out.
#[test]
fn an_animated_part_shows_each_step() {
    big(|| {
        let mut p = page(PAGE);
        show(&mut p);
        task(&mut p, "a = r.animate([{ width: '20px' }, { width: '70px' }], { duration: 1000 }); a.pause(); getComputedStyle(s).width");
        show(&mut p);
        for at in [500, 900, 100] {
            assert_eq!(layouts(&mut p, &format!("a.currentTime = {at}")), 0, "a part at {at}");
        }
        let mut p = page(PAGE);
        show(&mut p);
        task(&mut p, "a = s.animate([{ transform: 'rotate(0)' }, { transform: 'rotate(90deg)' }], { duration: 1000 }); a.pause(); getComputedStyle(s).width");
        show(&mut p);
        for at in [500, 900, 100] {
            // The `<svg>` is a box of the page: it moves as any box with a transform does.
            layouts(&mut p, &format!("a.currentTime = {at}"));
        }
        let mut p = page(PAGE);
        show(&mut p);
        task(&mut p, "a = s.animate([{ height: '20px' }, { height: '100px' }], { duration: 1000 }); a.pause(); getComputedStyle(s).width");
        show(&mut p);
        assert!(layouts(&mut p, "a.currentTime = 500") > 0, "the height of the drawing moves the page");
    });
}
