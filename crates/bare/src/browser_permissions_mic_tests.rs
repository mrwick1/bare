//! Tests of `permissions.query({name: "microphone"})` with WebRTC on: it gives the decision that `getUserMedia` uses.

use crate::browser_fetch_tests::{reply, serve};
use crate::browser_xhr_tests::{browser, js, settle_for};
use std::time::Duration;

#[test]
fn the_microphone_state_follows_get_user_media() {
    crate::browser_webrtc::TEST.store(true, std::sync::atomic::Ordering::Relaxed);
    let srv = serve(|_| reply(404, &[], b""));
    let mut b = browser(srv.port);
    b.set_document_url(&format!("http://127.0.0.1:{}/page.html", srv.port)).unwrap();
    js(&mut b, "var out = []; navigator.permissions.query({name: 'microphone'}).then(function (p) { out.push(p.state); navigator.mediaDevices.getUserMedia({audio: true}).then(function () { out.push('got'); }, function (e) { out.push(e.name); }); })");
    settle_for(&mut b, Duration::from_millis(300));
    assert_eq!(js(&mut b, "out.join('|')"), "granted|got");
}
