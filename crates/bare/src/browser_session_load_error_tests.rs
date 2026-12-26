//! The window shows an error page when a load fails, not a blank page. A driver gets the failure (`Page::load_error`).

use crate::browser_session::*;
use std::time::Duration;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

#[test]
fn a_failed_live_load_shows_the_reason() {
    big(|| {
        // Port 1: the connection is refused.
        let mut c = SessionConfig::new("http://127.0.0.1:1/");
        c.live = true;
        c.error_page = true;
        let mut s = Session::new(c);
        s.run();
        let end = std::time::Instant::now() + Duration::from_secs(10);
        let mut text = None;
        while text.is_none() && std::time::Instant::now() < end {
            s.resume(&[]);
            text = s.browser().and_then(|b| b.script_text("document.body.textContent").ok()).map(|r| r.1);
            std::thread::sleep(Duration::from_millis(5));
        }
        let text = text.expect("an error page");
        assert!(text.contains("did not load") && text.contains("network error") && text.contains("http://127.0.0.1:1/"), "{text}");
    });
}

#[test]
fn a_failed_load_of_a_driver_is_an_error_and_not_a_page() {
    big(|| {
        let mut p = crate::page::Page::open("http://127.0.0.1:1/", (800, 600)).unwrap();
        assert!(p.wait_load(Duration::from_secs(10)).is_err());
        assert_eq!(p.load_error(), Some("network error: connect refused"));
        assert!(p.browser().is_none());
    });
}

#[test]
fn a_revoked_certificate_is_named() {
    assert_eq!(
        load_error_text("tls: certificate rejected: the certificate is revoked (http://ye1.c.lencr.org/39.crl)"),
        "network error: the certificate is revoked"
    );
    assert_eq!(load_error_text("tls: certificate rejected: Expired"), "network error: the certificate is not valid");
    assert_eq!(load_error_text("dns: no such host"), "network error: dns");
}
