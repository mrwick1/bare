//! A request for a picture says which kinds Bare reads: a server sends the smaller WebP file only to a client that asks for it.

use crate::browser_fetch_tests::*;
use bare_url::Url;
use std::sync::atomic::AtomicUsize;

#[test]
fn a_request_for_a_picture_asks_for_webp() {
    let srv = serve(|_| reply(200, &[("Content-Type", "image/png")], b"x"));
    let doc = Url::parse(&format!("http://127.0.0.1:{}/page", srv.port)).unwrap();
    let _ = crate::images::load(&mut bare_net::http::Client::new(), &format!("http://127.0.0.1:{}/i.png", srv.port), None, &std::sync::Arc::new(AtomicUsize::new(0)), Some(&doc), false);
    assert!(srv.recs()[0].header("accept")[0].starts_with("image/webp,"));
}

#[test]
fn a_picture_comes_from_the_cache_the_second_time() {
    let srv = serve(|_| reply(200, &[("Content-Type", "image/png"), ("Cache-Control", "public, max-age=3600")], b"x"));
    let url = format!("http://127.0.0.1:{}/i.png", srv.port);
    let mut client = bare_net::http::Client::new();
    for _ in 0..2 {
        let _ = crate::images::load(&mut client, &url, None, &std::sync::Arc::new(AtomicUsize::new(0)), None, false);
    }
    assert_eq!(srv.recs().len(), 1);
}
