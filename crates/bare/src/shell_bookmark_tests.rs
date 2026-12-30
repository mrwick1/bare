//! Bookmarks (`design-profile-daily.md`, part 3): the file, Ctrl+D, the star, and the first rows of the suggestions.

use crate::browser_session::SessionConfig;
use crate::page::Page;
use crate::profile::Profile;
use crate::resources::test_server::{Reply, Server, serve};
use crate::shell::Shell;
use bare_net::http::Client;
use bare_window::{App, Control, Event, Mods};
use std::path::PathBuf;
use std::time::Duration;

const NO: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };
const LIMIT: Duration = Duration::from_secs(10);

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bare-bookmark-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

fn site() -> Server {
    serve(|path| match path {
        "/cats" => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>All about cats</title>"),
        "/cars" => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>All about cars</title>"),
        _ => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>Home</title>"),
    })
}

fn shell(url: &str, p: &Profile) -> Shell {
    let mut page = Page::open_cfg(SessionConfig::new(url), (800, 600)).unwrap();
    page.wait_load(LIMIT).unwrap();
    let mut s = Shell::new(page, url, Client::new(), (800, 600));
    s.use_profile(p.clone());
    s.set_chrome(true);
    s.resize(800, 600);
    s.tick(&mut Control::default());
    s
}

fn key(s: &mut Shell, key: &str, ctrl: bool) {
    let mut ctl = Control::default();
    for pressed in [true, false] {
        let text = (key.chars().count() == 1 && !ctrl && pressed).then(|| key.to_string());
        s.event(Event::Key { key: key.into(), code: "", pressed, repeat: false, text, mods: Mods { ctrl, ..NO } }, &mut ctl);
    }
}

fn click(s: &mut Shell, x: i32, y: i32) {
    let mut ctl = Control::default();
    for pressed in [true, false] {
        s.event(Event::PointerButton { x: x as f64, y: y as f64, button: 0, buttons: 0, pressed, mods: NO }, &mut ctl);
    }
}

fn pair(url: &str, title: &str) -> (String, String) {
    (url.to_string(), title.to_string())
}

#[test]
fn the_bookmarks_go_to_the_profile_and_come_back() {
    let d = dir("round");
    let p = Profile::open(&d).unwrap();
    assert!(p.load_bookmarks().is_empty());
    let list = vec![pair("https://a.test/", "A"), pair("https://b.test/", "")];
    p.save_bookmarks(&list).unwrap();
    assert_eq!(p.load_bookmarks(), list);
    let f = d.join("bookmarks.bin");
    let mut b = std::fs::read(&f).unwrap();
    b[10] ^= 1;
    std::fs::write(&f, b).unwrap();
    assert!(p.load_bookmarks().is_empty(), "a damaged file gives no bookmarks");
}

#[test]
fn ctrl_d_adds_the_page_and_removes_it() {
    big(|| {
        let server = site();
        let p = Profile::open(&dir("ctrl-d")).unwrap();
        let mut s = shell(&server.url("/cats"), &p);
        assert!(!s.is_bookmark());
        key(&mut s, "d", true);
        assert!(s.is_bookmark());
        assert_eq!(p.load_bookmarks(), vec![pair(&server.url("/cats"), "All about cats")]);
        // A new window of the profile knows the bookmark.
        let mut again = shell(&server.url("/cats"), &p);
        assert!(again.is_bookmark());
        key(&mut again, "d", true);
        assert!(!again.is_bookmark());
        assert!(p.load_bookmarks().is_empty());
    });
}

#[test]
fn a_click_on_the_star_adds_the_page() {
    big(|| {
        let server = site();
        let p = Profile::open(&dir("star")).unwrap();
        let mut s = shell(&server.url("/cars"), &p);
        s.event(Event::PointerMove { x: 300.0, y: 1.0, buttons: 0, mods: NO }, &mut Control::default());
        let star = s.edge_places().star;
        click(&mut s, (star.x0 + star.x1) / 2, (star.y0 + star.y1) / 2);
        assert!(s.is_bookmark());
        assert_eq!(p.load_bookmarks().len(), 1);
    });
}

#[test]
fn bookmarks_come_first_in_the_suggestions() {
    big(|| {
        let server = site();
        let p = Profile::open(&dir("first")).unwrap();
        p.save_bookmarks(&[pair(&server.url("/cars"), "All about cars")]).unwrap();
        let mut s = shell(&server.url("/cats"), &p);
        for _ in 0..3 {
            s.open(&server.url("/cats"), false).unwrap();
            s.page().wait_load(LIMIT).unwrap();
            s.tick(&mut Control::default());
        }
        s.open(&server.url("/"), false).unwrap();
        s.page().wait_load(LIMIT).unwrap();
        s.tick(&mut Control::default());
        key(&mut s, "l", true);
        for c in "about".chars() {
            key(&mut s, &c.to_string(), false);
        }
        // The bookmark was never visited and the cats page was visited 4 times: the bookmark is still first.
        assert_eq!(s.suggestions(), vec![server.url("/cars"), server.url("/cats")]);
    });
}
