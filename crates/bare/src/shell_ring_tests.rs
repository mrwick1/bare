//! The ring (`shell_view.rs`): hold the right button, move, release.

use crate::browser_session::SessionConfig;
use crate::page::Page;
use crate::resources::test_server::{Reply, Server, serve};
use crate::shell::Shell;
use crate::shell_keys::Mode;
use crate::shell_view::{DOWN_LEFT, UP, ring_spoke};
use bare_net::http::Client;
use bare_window::{App, Control, Event, Mods};
use std::time::{Duration, Instant};

const NO: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };
const LIMIT: Duration = Duration::from_secs(10);
const MID: (f64, f64) = (400.0, 300.0);

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

fn site() -> Server {
    serve(|path| Reply::new(200, Some("text/html"), format!("<!DOCTYPE html><title>{}</title><body style='margin:0;background:#f00'>", &path[1..])))
}

/// A shell with the pages `one`, `two`, ... of `n`. The last one is current.
fn shell(server: &Server, n: usize) -> Shell {
    let url = |i: usize| server.url(["/one", "/two", "/three", "/four", "/five"][i]);
    let mut p = Page::open_cfg(SessionConfig::new(&url(0)), (800, 600)).unwrap();
    p.wait_load(LIMIT).unwrap();
    let mut s = Shell::new(p, &url(0), Client::new(), (800, 600));
    s.set_chrome(true);
    s.resize(800, 600);
    s.tick(&mut Control::default());
    for i in 1..n {
        s.open(&url(i), true).unwrap();
        s.page().wait_load(LIMIT).unwrap();
        s.tick(&mut Control::default());
    }
    s
}

fn js(s: &mut Shell, src: &str) -> String {
    use crate::eng_new::Peek;
    let b = s.page().browser().unwrap();
    let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    b.it.display(v)
}

/// The page writes the pointer events that it sees to `log`.
fn log(s: &mut Shell) {
    js(s, "window.log = ''; for (const t of ['mousedown', 'mousemove', 'mouseup', 'wheel']) addEventListener(t, e => log += t + e.button + ' ')");
}

fn button(s: &mut Shell, (x, y): (f64, f64), button: u8, pressed: bool, mods: Mods) {
    let buttons = if pressed { [1, 4, 2][button as usize] } else { 0 };
    s.event(Event::PointerButton { x, y, button, buttons, pressed, mods }, &mut Control::default());
}

fn drag(s: &mut Shell, (x, y): (f64, f64)) {
    s.event(Event::PointerMove { x, y, buttons: 2, mods: NO }, &mut Control::default());
}

/// Hold the right button at `from`, and move by `d`.
fn hold(s: &mut Shell, from: (f64, f64), d: (f64, f64)) {
    button(s, from, 2, true, NO);
    drag(s, (from.0 + d.0, from.1 + d.1));
}

fn flick(s: &mut Shell, d: (f64, f64)) {
    hold(s, MID, d);
    button(s, (MID.0 + d.0, MID.1 + d.1), 2, false, NO);
    assert!(s.ring().is_none());
}

fn escape(s: &mut Shell) {
    s.event(Event::Key { key: "Escape".into(), code: "", pressed: true, repeat: false, text: None, mods: NO }, &mut Control::default());
}

/// Draw frames until the motion of the ring ends. Gives how many.
fn settle(s: &mut Shell, out: &mut [u32]) -> usize {
    for n in 1..100 {
        assert!(s.frame(&mut Control::default(), out));
        let (grow, heat) = s.ring_motion().unwrap();
        if grow == 1.0 && heat.is_none_or(|t| t == 1.0) {
            return n;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    panic!("the motion does not end");
}

fn hot(s: &Shell) -> Option<String> {
    s.ring().unwrap().1.map(str::to_string)
}

fn until(s: &mut Shell, what: &str, done: impl Fn(&mut Shell) -> bool) {
    let end = Instant::now() + LIMIT;
    while !done(s) {
        assert!(Instant::now() < end, "{what}");
        s.tick(&mut Control::default());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn each_direction_has_its_thing() {
    big(|| {
        let server = site();
        let mut s = shell(&server, 5);
        js(&mut s, "history.pushState(null, '', '/a'); history.pushState(null, '', '/b'); history.back()");
        until(&mut s, "no back", |s| js(s, "location.pathname") == "/a");
        for (d, want) in [((-90.0, 0.0), "Back"), ((90.0, 0.0), "Forward"), ((0.0, -70.0), "four"), ((-90.0, -50.0), "three"), ((90.0, -50.0), "two"), ((0.0, 70.0), "Close page"), ((-90.0, 50.0), "Reload"), ((90.0, 50.0), "New page")] {
            hold(&mut s, MID, d);
            assert_eq!(hot(&s).as_deref(), Some(want));
            escape(&mut s);
            button(&mut s, MID, 2, false, NO);
        }
    });
}

#[test]
fn a_release_does_what_the_ring_says() {
    big(|| {
        let server = site();
        let mut s = shell(&server, 3);
        flick(&mut s, (0.0, -70.0));
        assert_eq!(s.current(), 1, "the page shown before this one");
        flick(&mut s, (0.0, -70.0));
        assert_eq!(s.current(), 2, "and back again");
        flick(&mut s, (0.0, 70.0));
        assert_eq!((s.len(), s.current()), (2, 1));
        js(&mut s, "window.old = 1");
        flick(&mut s, (-90.0, 50.0));
        until(&mut s, "no reload", |s| !s.page().loading() && s.page().browser().is_some() && js(s, "typeof old") == "undefined");
        flick(&mut s, (90.0, 50.0));
        assert_eq!((s.len(), s.mode()), (2, Mode::Command), "the box asks for the new page");
    });
}

#[test]
fn the_ring_goes_back_and_forward_between_documents() {
    big(|| {
        let server = site();
        let mut s = shell(&server, 1);
        hold(&mut s, MID, (-90.0, 0.0));
        assert_eq!(s.ring().unwrap().0, ["Reload", "New page"], "only what is possible");
        assert_eq!(hot(&s), None);
        button(&mut s, MID, 2, false, NO);
        let at = |s: &mut Shell, end: &str| !s.page().loading() && s.page().browser().is_some() && js(s, "location.pathname") == end;
        js(&mut s, "location.href = '/next'");
        until(&mut s, "no next page", |s| at(s, "/next"));
        flick(&mut s, (-90.0, 0.0));
        until(&mut s, "the ring did not go back", |s| at(s, "/one"));
        flick(&mut s, (90.0, 0.0));
        until(&mut s, "the ring did not go forward", |s| at(s, "/next"));
    });
}

#[test]
fn a_right_click_goes_to_the_page() {
    big(|| {
        let server = site();
        let mut s = shell(&server, 2);
        log(&mut s);
        button(&mut s, MID, 2, true, NO);
        drag(&mut s, (403.0, 302.0));
        assert_eq!((js(&mut s, "log"), s.ring().is_none()), (String::new(), true));
        button(&mut s, (403.0, 302.0), 2, false, NO);
        assert_eq!(js(&mut s, "log"), "mousedown2 mouseup2 ");
    });
}

#[test]
fn the_page_sees_nothing_of_the_ring() {
    big(|| {
        let server = site();
        let mut s = shell(&server, 2);
        log(&mut s);
        hold(&mut s, MID, (0.0, -70.0));
        button(&mut s, MID, 0, true, NO);
        button(&mut s, MID, 0, false, NO);
        s.event(Event::Wheel { x: 400.0, y: 300.0, dx: 0.0, dy: 100.0, mods: NO }, &mut Control::default());
        // The way back to the middle cancels.
        drag(&mut s, (402.0, 301.0));
        assert_eq!(hot(&s), None);
        button(&mut s, (402.0, 301.0), 2, false, NO);
        assert_eq!((s.current(), s.ring().is_none(), js(&mut s, "log")), (1, true, String::new()));
        // Escape cancels too, and the release after it is not a click.
        hold(&mut s, MID, (0.0, -70.0));
        escape(&mut s);
        assert!(s.ring().is_none());
        button(&mut s, (400.0, 230.0), 2, false, NO);
        assert_eq!((s.current(), js(&mut s, "log")), (1, String::new()));
    });
}

#[test]
fn shift_gives_the_right_button_to_the_page() {
    big(|| {
        let server = site();
        let mut s = shell(&server, 2);
        log(&mut s);
        button(&mut s, MID, 2, true, Mods { shift: true, ..NO });
        drag(&mut s, (400.0, 200.0));
        assert!(s.ring().is_none());
        button(&mut s, (400.0, 200.0), 2, false, NO);
        assert_eq!(js(&mut s, "log"), "mousedown2 mousemove0 mouseup2 ");
    });
}

#[test]
fn a_lost_release_closes_the_ring() {
    big(|| {
        let server = site();
        let mut s = shell(&server, 2);
        hold(&mut s, MID, (0.0, -70.0));
        s.event(Event::PointerMove { x: 400.0, y: 230.0, buttons: 0, mods: NO }, &mut Control::default());
        assert_eq!((s.ring().is_none(), s.current()), (true, 1));
        log(&mut s);
        button(&mut s, MID, 0, true, NO);
        button(&mut s, MID, 0, false, NO);
        assert_eq!(js(&mut s, "log"), "mousedown0 mouseup0 ");
    });
}

#[test]
fn a_page_that_opens_by_itself_closes_the_ring() {
    big(|| {
        let server = site();
        let mut s = shell(&server, 2);
        hold(&mut s, MID, (0.0, 70.0));
        s.open(&server.url("/three"), true).unwrap();
        s.tick(&mut Control::default());
        assert!(s.ring().is_none());
        button(&mut s, (400.0, 370.0), 2, false, NO);
        assert_eq!(s.len(), 3);
    });
}

#[test]
fn near_a_corner_the_direction_and_the_places_both_work() {
    big(|| {
        let server = site();
        let mut s = shell(&server, 3);
        // Not on the edge, which takes its own clicks.
        let at = (790.0, 590.0);
        hold(&mut s, at, (-10.0, -5.0));
        assert_eq!(hot(&s), None, "the ring is not around the pointer, but nothing is picked");
        drag(&mut s, (790.0, 520.0));
        assert_eq!(hot(&s).as_deref(), Some("two"));
        let r = ring_spoke((800, 600), at, DOWN_LEFT);
        assert!(r.x0 >= 0 && r.x1 <= 800 && r.y1 <= 600);
        drag(&mut s, ((r.x0 + r.x1) as f64 / 2.0, (r.y0 + r.y1) as f64 / 2.0));
        assert_eq!(hot(&s).as_deref(), Some("Reload"));
    });
}

#[test]
fn the_ring_draws_the_pick_in_a_window_of_any_size() {
    big(|| {
        let server = site();
        let mut s = shell(&server, 5);
        hold(&mut s, MID, (0.0, -70.0));
        let r = ring_spoke((800, 600), MID, UP);
        let mut out = vec![0u32; 800 * 600];
        settle(&mut s, &mut out);
        let at = |x: i32, y: i32| out[(y * 800 + x) as usize] & 0xFF_FFFF;
        assert_eq!(at((r.x0 + r.x1) / 2, r.y0 + 4), 0x1D_232B, "the picked one is dark");
        assert_ne!(at(20, 500), 0xFF_0000, "the page is dimmed");
        escape(&mut s);
        for (scale, w, h) in [(1.0, 1, 1), (2.0, 90, 50), (1.5, 333, 211), (2.0, 1600, 1200)] {
            s.scale(scale);
            s.resize(w, h);
            button(&mut s, (0.0, 40.0), 2, false, NO);
            hold(&mut s, (0.0, 40.0), (0.0, -70.0));
            s.frame(&mut Control::default(), &mut vec![0u32; (w * h) as usize]);
            assert!(s.ring().is_some());
            escape(&mut s);
        }
    });
}

#[test]
fn the_ring_opens_in_a_short_motion_and_then_stops() {
    big(|| {
        let server = site();
        let mut s = shell(&server, 3);
        let mut out = vec![0u32; 800 * 600];
        hold(&mut s, MID, (0.0, -70.0));
        let from = Instant::now();
        assert!(settle(&mut s, &mut out) >= 7, "it does not jump");
        assert!(from.elapsed() < Duration::from_secs(5));
        // The end is a still picture.
        let still = out.clone();
        std::thread::sleep(Duration::from_millis(20));
        s.frame(&mut Control::default(), &mut out);
        assert!(out == still);
        // A new pick starts from what shows, also after a long wait.
        drag(&mut s, (300.0, 350.0));
        s.frame(&mut Control::default(), &mut out);
        assert!(s.ring_motion().unwrap().1.is_some_and(|t| t > 0.0 && t < 0.2));
        // A page that changes under the ring shows the change.
        js(&mut s, "setTimeout(() => document.body.style.background = '#00f')");
        until(&mut s, "the timer did not run", |s| js(s, "document.body.style.background").contains("0, 0, 255") || js(s, "document.body.style.background") == "#00f");
        settle(&mut s, &mut out);
        assert_eq!(out[500 * 800 + 20] >> 16 & 255, 0x1D * 0x38 / 255, "no red is left");
        // A release acts at once: it does not wait for the motion.
        button(&mut s, (400.0, 230.0), 2, false, NO);
        assert_eq!(s.current(), 1);
    });
}
