//! The chrome band of the window (`shell_chrome.rs`): the page draws below it, gets a smaller viewport, and sees the pointer moved.

use crate::browser_session::SessionConfig;
use crate::page::Page;
use crate::resources::test_server::{Reply, Server, serve};
use crate::shell::Shell;
use crate::shell_chrome::TOP;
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

/// A shell with the chrome, on an 800x600 window.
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

#[test]
fn the_page_gets_the_window_less_the_band() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/"));
        s.page().wait_load(LIMIT).unwrap();
        assert_eq!(js(&mut s, "innerWidth + 'x' + innerHeight"), format!("800x{}", 600 - TOP));
    });
}

#[test]
fn the_page_draws_below_the_band() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/"));
        let mut ctl = Control::default();
        s.tick(&mut ctl);
        let mut out = vec![0u32; 800 * 600];
        assert!(s.frame(&mut ctl, &mut out));
        let at = |x: usize, y: u32| out[y as usize * 800 + x] & 0xFF_FFFF;
        assert_eq!(at(400, TOP), 0xFF_0000, "the first row of the page");
        assert_eq!(at(400, 599), 0xFF_0000, "the last row of the page");
        assert_ne!(at(400, TOP - 1), 0xFF_0000, "the band");
        assert_ne!(at(400, 0), 0xFF_0000, "the band");
    });
}

#[test]
fn a_click_below_the_band_reaches_the_page_at_its_own_place() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/blank"));
        // The link is at page y 0..100: window y TOP + 50 is on it.
        click(&mut s, 10.0, (TOP + 50) as f64);
        ticks(&mut s);
        assert_eq!(s.len(), 2, "the click did not reach the link");
    });
}

#[test]
fn a_click_on_the_band_does_not_reach_the_page() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/blank"));
        // Window y 50 is in the band; without the band it is on the link.
        click(&mut s, 10.0, 50.0);
        ticks(&mut s);
        assert_eq!(s.len(), 1, "the click on the band reached the page");
    });
}

#[test]
fn the_band_scales_with_the_window() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/"));
        s.scale(2.0);
        s.resize(1600, 1200);
        s.page().wait_load(LIMIT).unwrap();
        assert_eq!(js(&mut s, "innerWidth + 'x' + innerHeight"), format!("800x{}", 600 - TOP));
        let mut ctl = Control::default();
        s.tick(&mut ctl);
        let mut out = vec![0u32; 1600 * 1200];
        assert!(s.frame(&mut ctl, &mut out));
        assert_eq!(out[(2 * TOP) as usize * 1600 + 800] & 0xFF_FFFF, 0xFF_0000);
        assert_ne!(out[(2 * TOP - 1) as usize * 1600 + 800] & 0xFF_FFFF, 0xFF_0000);
    });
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

#[test]
fn a_click_on_a_tab_shows_it_and_on_its_cross_closes_it() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/second"));
        s.open(&server.url("/none"), true).unwrap();
        assert_eq!(s.current(), 1);
        let p = crate::shell_chrome::places(800, 2);
        press(&mut s, mid(p.tabs[0]), 0);
        assert_eq!(s.current(), 0);
        press(&mut s, ((p.tabs[1].x1 - 10) as f64, mid(p.tabs[1]).1), 0);
        assert_eq!((s.len(), s.current()), (1, 0));
    });
}

#[test]
fn a_middle_click_closes_a_tab() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/second"));
        s.open(&server.url("/none"), true).unwrap();
        s.page().wait_load(LIMIT).unwrap();
        press(&mut s, mid(crate::shell_chrome::places(800, 2).tabs[0]), 1);
        assert_eq!(s.len(), 1);
        assert!(s.page().url().unwrap().ends_with("/none"));
    });
}

#[test]
fn the_plus_opens_a_page() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/second"));
        press(&mut s, mid(crate::shell_chrome::places(800, 1).new_tab), 0);
        assert_eq!((s.len(), s.current()), (2, 1));
    });
}

#[test]
fn back_forward_and_reload_buttons_move_in_the_history() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/second"));
        js(&mut s, "history.pushState(null, '', '/pushed')");
        let b = crate::shell_chrome::places(800, 1).buttons;
        press(&mut s, mid(b[0]), 0);
        until(&mut s, "back did not go back", |s| js(s, "location.pathname") == "/second");
        press(&mut s, mid(b[1]), 0);
        until(&mut s, "forward did not go forward", |s| js(s, "location.pathname") == "/pushed");
        js(&mut s, "window.mark = 1");
        press(&mut s, mid(b[2]), 0);
        until(&mut s, "reload did not load the page again", |s| s.page().browser().is_some() && js(s, "String(window.mark)") == "undefined");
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
        assert_eq!(s.loading_bar(), crate::shell_chrome::Load::Done);
    });
}
