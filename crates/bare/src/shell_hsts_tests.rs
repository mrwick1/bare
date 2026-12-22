//! The HSTS hosts in the profile (`design-safety.md`, part 1): `hsts.bin`, written by the shell and read by the next window.

use crate::browser_session::SessionConfig;
use crate::page::Page;
use crate::profile::Profile;
use crate::shell::Shell;
use bare_net::http::{Client, Request};
use bare_url::Url;
use bare_window::{App, Control};
use std::path::PathBuf;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bare-hsts-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn the_hosts_go_to_the_profile_and_come_back() {
    let p = Profile::open(&dir("round")).unwrap();
    assert!(p.load_hsts().is_empty());
    let list = vec![("a.test".to_string(), 1_900_000_000, true), ("b.test".to_string(), 1_900_000_001, false)];
    p.save_hsts(&list).unwrap();
    assert_eq!(p.load_hsts(), list);
}

fn upgraded(c: &Client, url: &str) -> bool {
    let url = Url::parse(url).unwrap();
    c.fork().send_once(&Request::get(&url), 1024).is_ok_and(|r| r.status == 307)
}

#[test]
fn a_new_window_knows_the_hosts_of_the_last_one() {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        let p = Profile::open(&dir("window")).unwrap();
        let net = Client::new();
        let page = Page::open_cfg(SessionConfig::new("about:blank"), (800, 600)).unwrap();
        let mut s = Shell::new(page, "about:blank", net.fork(), (800, 600));
        s.use_profile(p.clone());
        net.note_hsts("hsts.test", "max-age=100000; includeSubDomains");
        s.tick(&mut Control::default());
        assert_eq!(p.load_hsts().len(), 1, "the tick writes the new host");
        drop(s);
        // The next window: a new client, the same profile.
        let net = Client::new();
        assert!(!upgraded(&net, "http://www.hsts.test/"));
        let page = Page::open_cfg(SessionConfig::new("about:blank"), (800, 600)).unwrap();
        let mut s = Shell::new(page, "about:blank", net.fork(), (800, 600));
        s.use_profile(p.clone());
        assert!(upgraded(&net, "http://www.hsts.test/"));
    }).unwrap().join().unwrap();
}
