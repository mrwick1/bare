//! The legacy `addStream` and `addstream` event, which old sample pages use.

use crate::browser_fetch_tests::{reply, serve};
use crate::browser_xhr_tests::{browser, js, settle_for};
use std::time::Duration;

fn run(src: &str) -> String {
    crate::browser_webrtc::TEST.store(true, std::sync::atomic::Ordering::Relaxed);
    let srv = serve(|_| reply(404, &[], b""));
    let mut b = browser(srv.port);
    b.set_document_url(&format!("http://127.0.0.1:{}/page.html", srv.port)).unwrap();
    let r = js(&mut b, &format!("var out = [], finished = false; function fail(e) {{ out.push('fail ' + e); finished = true; }} {src}"));
    assert!(!["throw", "other", "unsupp", "limit"].iter().any(|p| r.starts_with(p)), "{r}");
    settle_for(&mut b, Duration::from_secs(15));
    js(&mut b, "out.join('|')")
}

#[test]
fn add_stream_sends_the_tracks_and_the_peer_gets_one_addstream() {
    let got = run("
        var a = new RTCPeerConnection(), b = new RTCPeerConnection();
        b.onaddstream = function (e) { out.push('stream ' + e.stream.getTracks().length + (e.stream === got)); finished = true; };
        var got; b.ontrack = function (e) { got = e.streams[0]; };
        navigator.mediaDevices.getUserMedia({ audio: true }).then(function (s) {
            a.addStream(s); a.addStream(s); out.push('senders ' + a.getSenders().length);
            return a.createOffer();
        }).then(function (o) { return a.setLocalDescription(o); })
          .then(function () { return b.setRemoteDescription(a.localDescription); }).catch(fail);");
    assert_eq!(got, "senders 1|stream 1true");
}

#[test]
fn a_canvas_context_has_the_default_font() {
    assert_eq!(run("out.push(document.createElement('canvas').getContext('2d').font); finished = true"), "10px sans-serif");
}
