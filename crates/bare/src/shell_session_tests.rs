//! Tab restore (`design-profile-daily.md`, part 1): the session file of the profile, lazy tabs, and the writes of the shell.

use crate::browser_session::SessionConfig;
use crate::page::Page;
use crate::profile::{Profile, Tabs};
use crate::resources::test_server::{Reply, Server, serve};
use crate::shell::Shell;
use bare_net::http::Client;
use bare_window::{App, Control};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(10);

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bare-session-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

fn site() -> Server {
    serve(|path| match path {
        "/two" => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>Two</title><p>two</p>"),
        "/three" => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>Three</title><p>three</p>"),
        _ => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>One</title><p>one</p>"),
    })
}

fn shell(url: &str) -> Shell {
    let mut p = Page::open_cfg(SessionConfig::new(url), (800, 600)).unwrap();
    p.wait_load(LIMIT).unwrap();
    Shell::new(p, url, Client::new(), (800, 600))
}

fn until(s: &mut Shell, what: &str, done: impl Fn(&mut Shell) -> bool) {
    let end = Instant::now() + LIMIT;
    while !done(s) {
        assert!(Instant::now() < end, "{what}");
        s.tick(&mut Control::default());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn tabs(list: &[(&str, &str)], cur: usize) -> Tabs {
    Tabs { cur, tabs: list.iter().map(|(u, n)| (u.to_string(), n.to_string())).collect() }
}

#[test]
fn the_tabs_go_to_the_profile_and_come_back() {
    let d = dir("round");
    let p = Profile::open(&d).unwrap();
    assert_eq!(p.load_tabs(), None);
    let t = tabs(&[("https://a.test/", "A"), ("about:blank", "")], 1);
    p.save_tabs(&t).unwrap();
    assert_eq!(p.load_tabs(), Some(t));
}

#[test]
fn a_damaged_session_file_gives_no_tabs() {
    let d = dir("damaged");
    let p = Profile::open(&d).unwrap();
    p.save_tabs(&tabs(&[("https://a.test/", "A")], 0)).unwrap();
    let f = d.join("session.bin");
    let mut b = std::fs::read(&f).unwrap();
    let n = b.len();
    b[n - 6] ^= 1;
    std::fs::write(&f, b).unwrap();
    assert_eq!(p.load_tabs(), None);
}

#[test]
fn restored_tabs_wait_until_they_are_shown() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/"));
        // The loaded page goes between the two restored tabs.
        s.restore(vec![(server.url("/two"), "Two".into()), (server.url("/three"), "Three".into())], 1);
        assert_eq!((s.len(), s.current()), (3, 1));
        assert_eq!(s.tab_names(), vec!["Two".to_string(), "One".into(), "Three".into()]);
        assert_eq!((s.loaded(0), s.loaded(2)), (false, false));
        assert_eq!(server.hits("/two") + server.hits("/three"), 0);
        assert!(s.switch(2));
        assert!(s.loaded(2));
        s.page().wait_load(LIMIT).unwrap();
        assert!(s.page().url().unwrap().ends_with("/three"));
        assert!(!s.loaded(0));
    });
}

#[test]
fn closing_the_current_tab_loads_the_restored_one_that_takes_its_place() {
    big(|| {
        let server = site();
        let mut s = shell(&server.url("/"));
        s.restore(vec![(server.url("/two"), "Two".into())], 1);
        assert!(!s.close(1));
        assert_eq!((s.len(), s.current()), (1, 0));
        assert!(s.loaded(0));
        s.page().wait_load(LIMIT).unwrap();
        assert!(s.page().url().unwrap().ends_with("/two"));
    });
}

#[test]
fn the_shell_writes_its_tabs_when_they_change_and_at_drop() {
    big(|| {
        let server = site();
        let d = dir("writes");
        let p = Profile::open(&d).unwrap();
        let mut s = shell(&server.url("/"));
        s.use_profile(p.clone());
        s.tick(&mut Control::default());
        assert_eq!(p.load_tabs().map(|t| t.tabs.len()), Some(1));
        s.open(&server.url("/two"), true).unwrap();
        s.page().wait_load(LIMIT).unwrap();
        until(&mut s, "the second tab was not written", |_| p.load_tabs().is_some_and(|t| t.tabs.len() == 2));
        assert!(s.switch(0));
        drop(s);
        let t = p.load_tabs().unwrap();
        assert_eq!(t.cur, 0);
        assert!(t.tabs[0].0.ends_with('/') && t.tabs[1].0.ends_with("/two"), "{t:?}");
        assert_eq!(t.tabs[1].1, "Two");
    });
}
