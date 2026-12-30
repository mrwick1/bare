//! The box (`shell_keys.rs`, `shell.rs`): editing the URL in the field, and the keys of other browsers.

use crate::browser_session::SessionConfig;
use crate::page::Page;
use crate::resources::test_server::{Reply, Server, serve};
use crate::shell::Shell;
use crate::shell_keys::{Act, Key, Keys, Mode};
use bare_net::http::Client;
use bare_window::{App, Control, Event, Mods};
use std::time::{Duration, Instant};

const NO: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };
const LIMIT: Duration = Duration::from_secs(10);

fn typed(k: &mut Keys, keys: &[Key]) -> Vec<Act> {
    keys.iter().flat_map(|key| k.key(*key, true, Instant::now()).acts).collect()
}

#[test]
fn the_first_typed_key_replaces_the_url() {
    let mut k = Keys::new();
    k.address("https://a.example/");
    assert_eq!((k.mode, k.bar), (Mode::Command, true));
    let acts = typed(&mut k, &[Key::plain("b"), Key::plain("."), Key::plain("c"), Key::plain("Enter")]);
    assert_eq!(acts.last(), Some(&Act::Go("b.c".into())));
    assert_eq!((k.mode, k.bar), (Mode::Normal, false));
}

#[test]
fn a_move_of_the_caret_keeps_the_url() {
    let mut k = Keys::new();
    k.address("a.example");
    let acts = typed(&mut k, &[Key::plain("End"), Key::plain("/"), Key::plain("Enter")]);
    assert_eq!(acts.last(), Some(&Act::Go("a.example/".into())));
}

#[test]
fn backspace_first_clears_the_url_and_escape_ends_the_bar() {
    let mut k = Keys::new();
    k.address("a.example");
    typed(&mut k, &[Key::plain("Backspace")]);
    assert_eq!(k.line, "");
    let acts = typed(&mut k, &[Key::plain("Escape")]);
    assert_eq!(acts, vec![Act::Cancel]);
    assert_eq!((k.mode, k.bar), (Mode::Normal, false));
}

#[test]
fn the_colon_line_is_not_the_bar() {
    let mut k = Keys::new();
    k.address("x");
    typed(&mut k, &[Key::plain("Escape"), Key::plain(":")]);
    assert_eq!((k.mode, k.bar), (Mode::Command, false));
    let acts = typed(&mut k, &[Key::plain("q"), Key::plain("Enter")]);
    assert_eq!(acts.last(), Some(&Act::Run("q".into())));
}

#[test]
fn the_keys_of_other_browsers_work_in_normal_and_insert() {
    for mode in [Mode::Normal, Mode::Insert] {
        let mut k = Keys::new();
        k.mode = mode;
        let mut one = |key: Key| k.key(key, true, Instant::now());
        assert_eq!(one(Key::ctrl("l")).acts, vec![Act::Address]);
        assert_eq!(one(Key::ctrl("t")).acts, vec![Act::NewTab]);
        assert_eq!(one(Key::ctrl("w")).acts, vec![Act::ClosePage]);
        assert_eq!(one(Key::ctrl("Tab")).acts, vec![Act::NextPage]);
        assert_eq!(one(Key::ctrl("PageDown")).acts, vec![Act::NextPage]);
        assert_eq!(one(Key::ctrl("PageUp")).acts, vec![Act::PrevPage]);
        assert_eq!(one(Key::ctrl("r")).acts, vec![Act::Reload]);
        assert_eq!(one(Key::plain("F5")).acts, vec![Act::Reload]);
        // Other keys with Ctrl still go to the page.
        assert!(!one(Key::ctrl("c")).eat);
    }
}

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

fn site() -> Server {
    serve(|path| match path {
        "/two" => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>Two</title><p>two</p>"),
        _ => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>One</title><p>one</p>"),
    })
}

fn shell(url: &str) -> Shell {
    let mut p = Page::open_cfg(SessionConfig::new(url), (800, 600)).unwrap();
    p.wait_load(LIMIT).unwrap();
    let mut s = Shell::new(p, url, Client::new(), (800, 600));
    s.set_chrome(true);
    s.resize(800, 600);
    s
}

fn key(s: &mut Shell, key: &str, ctrl: bool) {
    let mut ctl = Control::default();
    let mods = Mods { ctrl, ..NO };
    for pressed in [true, false] {
        let text = (key.chars().count() == 1 && !ctrl && pressed).then(|| key.to_string());
        s.event(Event::Key { key: key.into(), code: "", pressed, repeat: false, text, mods }, &mut ctl);
    }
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
fn a_click_on_the_site_then_typing_opens_the_url() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/"));
        let mut ctl = Control::default();
        s.event(Event::PointerMove { x: 300.0, y: 1.0, buttons: 0, mods: NO }, &mut ctl);
        let f = s.edge_places().site;
        let (x, y) = ((f.x0 + 10) as f64, ((f.y0 + f.y1) / 2) as f64);
        for pressed in [true, false] {
            s.event(Event::PointerButton { x, y, button: 0, buttons: 0, pressed, mods: NO }, &mut ctl);
        }
        assert_eq!(s.mode(), Mode::Command);
        for c in server.url("/two").chars() {
            key(&mut s, &c.to_string(), false);
        }
        key(&mut s, "Enter", false);
        until(&mut s, "the typed URL did not open", |s| s.page().url().is_some_and(|u| u.ends_with("/two")));
        assert_eq!(s.len(), 1);
    });
}

#[test]
fn ctrl_t_asks_for_an_address_and_opens_it_in_a_new_page() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/"));
        key(&mut s, "t", true);
        assert_eq!((s.len(), s.mode()), (1, Mode::Command), "no page before the answer");
        key(&mut s, "Escape", false);
        assert_eq!((s.len(), s.mode()), (1, Mode::Normal));
        key(&mut s, "t", true);
        for c in server.url("/two").chars() {
            key(&mut s, &c.to_string(), false);
        }
        key(&mut s, "Enter", false);
        until(&mut s, "the new tab did not open the URL", |s| s.page().url().is_some_and(|u| u.ends_with("/two")));
        assert_eq!(s.len(), 2);
    });
}
