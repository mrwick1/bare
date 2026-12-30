//! The suggestions of the address bar (`design-profile-daily.md`, part 2): pages of the history that match the typed text.

use crate::browser_session::SessionConfig;
use crate::page::Page;
use crate::resources::test_server::{Reply, Server, serve};
use crate::shell::Shell;
use crate::shell_keys::{Act, Key, Keys};
use bare_net::http::Client;
use bare_window::{App, Control, Event, Mods};
use std::time::{Duration, Instant};

const NO: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };
const LIMIT: Duration = Duration::from_secs(10);

#[test]
fn up_and_down_in_the_bar_move_in_the_suggestions() {
    let mut k = Keys::new();
    k.address("x");
    assert_eq!(k.key(Key::plain("ArrowDown"), true, Instant::now()).acts, vec![Act::Suggest(1)]);
    assert_eq!(k.key(Key::plain("ArrowUp"), true, Instant::now()).acts, vec![Act::Suggest(-1)]);
    // The `:` line still walks its own history.
    let mut k = Keys::new();
    k.command_line("open ");
    assert_eq!(k.key(Key::plain("ArrowUp"), true, Instant::now()).acts, vec![Act::Redraw]);
}

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

fn site() -> Server {
    serve(|path| match path {
        "/cats" => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>All about cats</title>"),
        "/dogs" => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>All about dogs</title>"),
        _ => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>Home</title>"),
    })
}

/// A shell with the edge whose history has the cats and dogs pages, back on the home page.
fn shell(server: &Server) -> Shell {
    let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (800, 600)).unwrap();
    p.wait_load(LIMIT).unwrap();
    let mut s = Shell::new(p, &server.url("/"), Client::new(), (800, 600));
    s.set_chrome(true);
    s.resize(800, 600);
    for path in ["/cats", "/dogs"] {
        s.open(&server.url(path), true).unwrap();
        s.page().wait_load(LIMIT).unwrap();
        s.tick(&mut Control::default());
    }
    s.switch(0);
    s
}

fn key(s: &mut Shell, key: &str, ctrl: bool) {
    let mut ctl = Control::default();
    for pressed in [true, false] {
        let text = (key.chars().count() == 1 && !ctrl && pressed).then(|| key.to_string());
        s.event(Event::Key { key: key.into(), code: "", pressed, repeat: false, text, mods: Mods { ctrl, ..NO } }, &mut ctl);
    }
}

fn typed(s: &mut Shell, text: &str) {
    for c in text.chars() {
        key(s, &c.to_string(), false);
    }
}

fn until_url(s: &mut Shell, end: &str) {
    let limit = Instant::now() + LIMIT;
    while !s.page().url().is_some_and(|u| u.ends_with(end)) {
        assert!(Instant::now() < limit, "{end} did not open");
        s.tick(&mut Control::default());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn typed_text_lists_the_matching_pages() {
    big(|| {
        let server = site();
        let mut s = shell(&server);
        key(&mut s, "l", true);
        assert_eq!(s.suggestions(), vec![server.url("/dogs"), server.url("/cats")], "the open pages, the last shown first");
        typed(&mut s, "about");
        assert_eq!(s.suggestions().len(), 2);
        typed(&mut s, " cat");
        assert_eq!(s.suggestions(), vec![server.url("/cats")]);
        key(&mut s, "Escape", false);
        assert!(s.suggestions().is_empty());
    });
}

#[test]
fn down_then_enter_opens_the_suggestion() {
    big(|| {
        let server = site();
        let mut s = shell(&server);
        key(&mut s, "l", true);
        typed(&mut s, "dogs");
        // Row 0 is the typed text.
        key(&mut s, "ArrowDown", false);
        key(&mut s, "Enter", false);
        until_url(&mut s, "/dogs");
    });
}

#[test]
fn a_click_on_a_suggestion_opens_it() {
    big(|| {
        let server = site();
        let mut s = shell(&server);
        key(&mut s, "l", true);
        typed(&mut s, "cats");
        s.suggestions();
        let r = crate::shell_view::box_row(800, 600, 1);
        let (x, y) = (((r.x0 + r.x1) / 2) as f64, ((r.y0 + r.y1) / 2) as f64);
        let mut ctl = Control::default();
        for pressed in [true, false] {
            s.event(Event::PointerButton { x, y, button: 0, buttons: 0, pressed, mods: NO }, &mut ctl);
        }
        until_url(&mut s, "/cats");
    });
}
