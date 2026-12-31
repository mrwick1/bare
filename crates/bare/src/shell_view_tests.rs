//! What the window shows over the page (`shell_view.rs`): the edge, the box and the strip of the pages.

use crate::browser_session::SessionConfig;
use crate::page::Page;
use crate::resources::test_server::{Reply, Server, serve};
use crate::shell::Shell;
use crate::shell_keys::Mode;
use crate::shell_view::{EDGE, box_row, strip_page};
use bare_net::http::Client;
use bare_window::{App, Control, Event, Mods};
use std::time::{Duration, Instant};

const NO: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };
const LIMIT: Duration = Duration::from_secs(10);

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

fn site() -> Server {
    serve(|path| match path {
        "/blank" => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>Blank</title><body style='margin:0'><a href='/second' target='_blank' style='display:block;width:200px;height:100px'>go</a>"),
        "/second" => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>Second</title><p>two</p>"),
        "/none" => Reply::new(200, Some("text/html"), "<!DOCTYPE html><p>no title</p>"),
        _ => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>Red</title><body style='margin:0;background:#f00'>"),
    })
}

/// A shell with the edge and the strip, on an 800x600 window.
fn shell(url: &str) -> Shell {
    let mut p = Page::open_cfg(SessionConfig::new(url), (800, 600)).unwrap();
    p.wait_load(LIMIT).unwrap();
    let mut s = Shell::new(p, url, Client::new(), (800, 600));
    s.set_chrome(true);
    s.resize(800, 600);
    s
}

fn js(s: &mut Shell, src: &str) -> String {
    use crate::eng_new::Peek;
    let b = s.page().browser().unwrap();
    let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    b.it.display(v)
}

fn click(s: &mut Shell, x: f64, y: f64) {
    let mut ctl = Control::default();
    s.event(Event::PointerMove { x, y, buttons: 0, mods: NO }, &mut ctl);
    for pressed in [true, false] {
        s.event(Event::PointerButton { x, y, button: 0, buttons: pressed as u16, pressed, mods: NO }, &mut ctl);
    }
}

/// Run the ticks for up to 300 ms: long enough for a click to open a page.
fn ticks(s: &mut Shell) {
    let end = Instant::now() + Duration::from_millis(300);
    while Instant::now() < end && s.len() == 1 {
        s.tick(&mut Control::default());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The middle of `r`, in window pixels.
fn mid(r: bare_paint::canvas::IRect) -> (f64, f64) {
    ((r.x0 + r.x1) as f64 / 2.0, (r.y0 + r.y1) as f64 / 2.0)
}

fn press(s: &mut Shell, (x, y): (f64, f64), button: u8) {
    let mut ctl = Control::default();
    for pressed in [true, false] {
        s.event(Event::PointerButton { x, y, button, buttons: 0, pressed, mods: NO }, &mut ctl);
    }
}

fn key(s: &mut Shell, key: &str, pressed: bool, mods: Mods) {
    let text = (key.chars().count() == 1 && !mods.ctrl && pressed).then(|| key.to_string());
    s.event(Event::Key { key: key.into(), code: "", pressed, repeat: false, text, mods }, &mut Control::default());
}

fn tap(s: &mut Shell, k: &str, mods: Mods) {
    key(s, k, true, mods);
    key(s, k, false, mods);
}

fn point(s: &mut Shell, x: f64, y: f64) {
    s.event(Event::PointerMove { x, y, buttons: 0, mods: NO }, &mut Control::default());
}

/// Wait until the edge that shows a new site is gone.
fn quiet(s: &mut Shell) {
    point(s, 400.0, 300.0);
    until(s, "the edge stays", |s| !s.edge());
}

fn frame(s: &mut Shell, w: usize, h: usize) -> Vec<u32> {
    let mut out = vec![0u32; w * h];
    let mut ctl = Control::default();
    s.tick(&mut ctl);
    assert!(s.frame(&mut ctl, &mut out));
    out.iter().map(|p| p & 0xFF_FFFF).collect()
}

const CTRL: Mods = Mods { ctrl: true, ..NO };

#[test]
fn the_page_has_the_whole_window() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/"));
        assert_eq!(js(&mut s, "innerWidth + 'x' + innerHeight"), "800x600");
        quiet(&mut s);
        assert!(frame(&mut s, 800, 600).iter().all(|&p| p == 0xFF_0000), "only the page shows");
    });
}

#[test]
fn a_new_site_shows_the_edge_for_a_moment() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/"));
        let mut ctl = Control::default();
        let next = s.tick(&mut ctl);
        assert!(s.edge());
        assert!(next.is_some(), "the window wakes to hide it");
        assert_ne!(frame(&mut s, 800, 600)[10 * 800 + 400], 0xFF_0000);
        quiet(&mut s);
        // The same site again shows no edge.
        s.page().navigate(Some(&server.url("/blank"))).unwrap();
        until(&mut s, "no second page", |s| s.page().url().is_some_and(|u| u.ends_with("/blank")));
        assert!(!s.edge());
    });
}

#[test]
fn the_edge_comes_with_the_pointer_and_takes_its_clicks() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/blank"));
        s.tick(&mut Control::default());
        quiet(&mut s);
        point(&mut s, 100.0, 20.0);
        assert!(!s.edge(), "the page keeps its top");
        point(&mut s, 100.0, 1.0);
        assert!(s.edge());
        point(&mut s, 100.0, 20.0);
        assert!(s.edge(), "it stays while the pointer is on it");
        // The link of the page is under this place, which moves the window.
        let p = s.edge_places();
        click(&mut s, (p.star.x0 - 20) as f64, 20.0);
        ticks(&mut s);
        assert_eq!(s.len(), 1);
        point(&mut s, 100.0, EDGE as f64 + 5.0);
        assert!(!s.edge());
        click(&mut s, 100.0, 50.0);
        ticks(&mut s);
        assert_eq!(s.len(), 2, "the click did not reach the link");
    });
}

#[test]
fn a_press_on_the_page_that_ends_on_the_edge_belongs_to_the_page() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/blank"));
        s.tick(&mut Control::default());
        quiet(&mut s);
        js(&mut s, "window.log = ''; for (const t of ['mousedown', 'mouseup']) addEventListener(t, () => log += t + ' ')");
        let mut ctl = Control::default();
        s.event(Event::PointerButton { x: 400.0, y: 300.0, button: 0, buttons: 1, pressed: true, mods: NO }, &mut ctl);
        s.event(Event::PointerMove { x: 400.0, y: 1.0, buttons: 1, mods: NO }, &mut ctl);
        assert!(!s.edge());
        s.event(Event::PointerButton { x: 400.0, y: 1.0, button: 0, buttons: 0, pressed: false, mods: NO }, &mut ctl);
        assert_eq!(js(&mut s, "log"), "mousedown mouseup ");
    });
}

#[test]
fn the_arrows_of_the_edge_move_in_the_history() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/second"));
        js(&mut s, "history.pushState(null, '', '/pushed')");
        point(&mut s, 100.0, 1.0);
        let p = s.edge_places();
        press(&mut s, mid(p.back), 0);
        until(&mut s, "back did not go back", |s| js(s, "location.pathname") == "/second");
        press(&mut s, mid(p.forward), 0);
        until(&mut s, "forward did not go forward", |s| js(s, "location.pathname") == "/pushed");
    });
}

/// Three pages, opened in the order `/second`, `/none`, `/`. The last one is current.
fn three(server: &Server) -> Shell {
    let mut s = shell(&server.url("/second"));
    s.tick(&mut Control::default());
    for path in ["/none", "/"] {
        s.open(&server.url(path), true).unwrap();
        s.page().wait_load(LIMIT).unwrap();
        s.tick(&mut Control::default());
    }
    s
}

#[test]
fn a_short_ctrl_tab_goes_to_the_last_page_and_back() {
    big(|| {
        let server = site();
        let mut s = three(&server);
        for want in [1, 2, 1] {
            key(&mut s, "Control", true, CTRL);
            tap(&mut s, "Tab", CTRL);
            assert_eq!(s.strip().map(|t| t.2), Some(false), "nothing shows for a short press");
            key(&mut s, "Control", false, NO);
            assert_eq!((s.current(), s.strip().is_none()), (want, true));
        }
    });
}

#[test]
fn ctrl_held_shows_the_strip_and_its_release_lands() {
    big(|| {
        let server = site();
        let mut s = three(&server);
        quiet(&mut s);
        tap(&mut s, "Tab", CTRL);
        let next = s.tick(&mut Control::default());
        assert!(next.is_some_and(|t| t <= Instant::now() + Duration::from_millis(120)), "the window wakes to show it");
        until(&mut s, "the strip does not show", |s| s.strip().is_some_and(|t| t.2));
        assert_eq!(s.strip().unwrap().0, [2, 1, 0], "the last shown first");
        tap(&mut s, "Tab", CTRL);
        assert_eq!(s.strip().unwrap().1, 2);
        tap(&mut s, "Tab", Mods { shift: true, ..CTRL });
        tap(&mut s, "Tab", Mods { shift: true, ..CTRL });
        assert_eq!(s.strip().unwrap().1, 0);
        // The picture of the red page is red, and each frame makes one picture.
        let r = strip_page(800, 600, &(0..3), 0);
        let mut out = Vec::new();
        for _ in 0..3 {
            out = frame(&mut s, 800, 600);
        }
        assert_eq!(out[(r.y0 + 40) as usize * 800 + (r.x0 + 60) as usize], 0xFF_0000);
        assert_eq!(out[300 * 800 + 400], 0xFF_0000, "the current page is under the strip");
        let r = strip_page(800, 600, &(0..3), 1);
        assert_eq!(out[(r.y0 + 60) as usize * 800 + (r.x0 + 60) as usize], 0xFF_FFFF, "the white page");
        tap(&mut s, "Escape", CTRL);
        assert!(s.strip().is_none());
        key(&mut s, "Control", false, NO);
        assert_eq!(s.current(), 2, "Escape stays here");
    });
}

#[test]
fn a_click_in_the_strip_shows_that_page() {
    big(|| {
        let server = site();
        let mut s = three(&server);
        point(&mut s, 100.0, 1.0);
        let p = s.edge_places();
        press(&mut s, mid(p.pages), 0);
        assert!(s.strip().unwrap().2);
        press(&mut s, mid(strip_page(800, 600, &(0..3), 2)), 0);
        assert_eq!((s.current(), s.strip().is_none()), (0, true));
    });
}

#[test]
fn a_lost_release_of_ctrl_lands_at_the_next_move() {
    big(|| {
        let server = site();
        let mut s = three(&server);
        tap(&mut s, "Tab", CTRL);
        point(&mut s, 400.0, 300.0);
        assert_eq!((s.current(), s.strip().is_none()), (1, true));
    });
}

#[test]
fn a_closed_page_gives_the_one_shown_before_it() {
    big(|| {
        let server = site();
        let mut s = three(&server);
        s.switch(0);
        s.tick(&mut Control::default());
        tap(&mut s, "w", CTRL);
        assert_eq!(s.len(), 2);
        assert!(s.page().url().unwrap().ends_with("/"), "not the neighbor");
    });
}

#[test]
fn the_box_goes_to_an_open_page_and_runs_a_command() {
    big(|| {
        let server = site();
        let mut s = three(&server);
        tap(&mut s, "l", CTRL);
        for c in ["s", "e", "c", "o"] {
            tap(&mut s, c, NO);
        }
        assert_eq!(s.labels(), ["Search for “seco”", "Second"]);
        tap(&mut s, "ArrowDown", NO);
        tap(&mut s, "Enter", NO);
        assert_eq!((s.len(), s.current(), s.mode()), (3, 0, Mode::Normal));
        tap(&mut s, "l", CTRL);
        for c in ["c", "l", "o", "s", "e"] {
            tap(&mut s, c, NO);
        }
        assert_eq!(s.labels(), ["Search for “close”", "Close this page"]);
        s.frame(&mut Control::default(), &mut vec![0; 800 * 600]);
        press(&mut s, mid(box_row(800, 600, 1)), 0);
        assert_eq!((s.len(), s.mode()), (2, Mode::Normal));
    });
}

#[test]
fn down_in_the_new_box_picks_an_open_page() {
    big(|| {
        let server = site();
        let mut s = three(&server);
        tap(&mut s, "l", CTRL);
        tap(&mut s, "ArrowDown", NO);
        tap(&mut s, "Enter", NO);
        assert_eq!(s.current(), 1, "the page shown before this one");
    });
}

#[test]
fn a_click_beside_the_box_closes_it_and_the_page_does_not_see_it() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/blank"));
        tap(&mut s, "l", CTRL);
        click(&mut s, 10.0, 60.0);
        ticks(&mut s);
        assert_eq!((s.len(), s.mode()), (1, Mode::Normal));
    });
}

#[test]
fn a_window_of_any_size_draws_the_view() {
    big(|| {
        let server = site();
        let mut s = three(&server);
        for (scale, w, h) in [(1.0, 1, 1), (2.0, 90, 50), (1.5, 333, 211), (2.0, 1600, 1200)] {
            s.scale(scale);
            s.resize(w, h);
            let mut out = vec![0u32; (w * h) as usize];
            point(&mut s, 0.0, 0.0);
            s.frame(&mut Control::default(), &mut out);
            tap(&mut s, "l", CTRL);
            s.frame(&mut Control::default(), &mut out);
            tap(&mut s, "Escape", NO);
            tap(&mut s, "Tab", CTRL);
            tap(&mut s, "Tab", CTRL);
            for _ in 0..4 {
                s.frame(&mut Control::default(), &mut out);
            }
            tap(&mut s, "Escape", CTRL);
        }
    });
}

#[test]
fn the_edge_tells_a_site_that_is_not_safe() {
    use crate::shell_view::site;
    assert_eq!(site("https://www.rust-lang.org/learn?x#y"), "rust-lang.org");
    assert_eq!(site("http://a.test:80/x"), "http://a.test:80");
    assert_eq!(site("https://good.test@evil.test/"), "evil.test");
    assert_eq!(site("about:blank"), "about:blank");
}

#[test]
fn a_tab_shows_the_title_or_else_the_url() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/second"));
        s.open(&server.url("/none"), true).unwrap();
        s.page().wait_load(LIMIT).unwrap();
        s.tick(&mut Control::default());
        assert_eq!(s.tab_names(), vec!["Second".to_string(), server.url("/none")]);
    });
}

/// Tick the shell until `done` holds.
fn until(s: &mut Shell, what: &str, done: impl Fn(&mut Shell) -> bool) {
    let end = Instant::now() + LIMIT;
    while !done(s) {
        assert!(Instant::now() < end, "{what}");
        s.tick(&mut Control::default());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_loading_bar_ends_at_the_load_event() {
    big(|| {
        let server = serve(|path| match path {
            "/slow" => {
                std::thread::sleep(Duration::from_secs(3));
                Reply::new(200, Some("text/plain"), "late")
            }
            _ => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>Late</title><script>addEventListener('load', () => fetch('/slow'))</script>"),
        });
        let mut s = shell(&server.url("/"));
        until(&mut s, "the fetch after load did not start", |s| s.page().browser().is_some_and(|b| b.pending_fetches() > 0));
        s.tick(&mut Control::default());
        assert_eq!(s.loading_bar(), crate::shell_view::Load::Done);
    });
}
