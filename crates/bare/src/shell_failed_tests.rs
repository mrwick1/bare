//! A window whose document does not load: the shell shows an error page with the reason, and the loading bar ends.

use crate::browser_session::SessionConfig;
use crate::page::Page;
use crate::shell::Shell;
use crate::shell_chrome::{Load, TOP};
use bare_net::http::Client;
use bare_window::{App, Control};
use std::time::{Duration, Instant};

/// A URL whose connection is refused: nothing listens on the port.
fn refused() -> String {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    format!("http://127.0.0.1:{port}/")
}

/// A window with the chrome on `url`, ticked until the load failed.
fn failed(url: &str, chrome: bool) -> Shell {
    let p = Page::open_cfg(SessionConfig::new(url), (800, 600)).unwrap();
    let mut s = Shell::new(p, url, Client::new(), (800, 600));
    s.set_chrome(chrome);
    s.resize(800, 600);
    let end = Instant::now() + Duration::from_secs(10);
    while s.page().load_error().is_none() {
        assert!(Instant::now() < end, "the load did not fail");
        s.tick(&mut Control::default());
        std::thread::sleep(Duration::from_millis(5));
    }
    s.tick(&mut Control::default());
    s
}

#[test]
fn a_failed_load_shows_the_reason_and_ends_the_loading_bar() {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        let url = refused();
        let mut s = failed(&url, true);
        assert_eq!(s.loading_bar(), Load::Done);
        // Agents and logs keep the kind only: the full text can name a host or a URL.
        assert_eq!(s.page().load_error(), Some("network error: connect refused"));
        // The window is the human's own: it shows the full text of the error.
        let why = s.page().load_reason().unwrap().to_string();
        assert!(why.starts_with("network error: connect refused: ") && why.contains("os error"), "{why}");
        let mut out = vec![0u32; 800 * 600];
        assert!(s.frame(&mut Control::default(), &mut out));
        let page = &out[TOP as usize * 800..];
        assert!(page.iter().any(|&p| p & 0xFF_FFFF != 0xFF_FFFF), "the error page has text");
    }).unwrap().join().unwrap();
}

#[test]
fn a_window_with_no_chrome_shows_the_error_page_too() {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        let mut s = failed(&refused(), false);
        let mut out = vec![0u32; 800 * 600];
        assert!(s.frame(&mut Control::default(), &mut out));
        assert!(out.iter().any(|&p| p & 0xFF_FFFF != 0xFF_FFFF), "the error page has text");
    }).unwrap().join().unwrap();
}
