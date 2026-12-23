//! Tests of WebRTC in a page (`shims/webrtc.js`, `browser_webrtc.rs`): two connections of one page connect over loopback, open a
//! data channel both ways, and the answerer gets the track of the offerer.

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
fn the_names_exist() {
    assert_eq!(
        run("out.push(typeof RTCPeerConnection, typeof MediaStream, typeof navigator.mediaDevices.getUserMedia, RTCRtpSender.getCapabilities('audio').codecs[0].mimeType); finished = true"),
        "function|function|function|audio/opus"
    );
}

#[test]
fn two_connections_talk_on_a_data_channel_and_send_a_track() {
    let got = run("
        var a = new RTCPeerConnection(), b = new RTCPeerConnection();
        a.onicecandidate = function (e) { if (e.candidate) b.addIceCandidate(e.candidate).catch(fail); };
        b.onicecandidate = function (e) { if (e.candidate) a.addIceCandidate(e.candidate).catch(fail); };
        var dc = a.createDataChannel('main-channel');
        dc.onopen = function () { out.push('a open'); dc.send('ping'); };
        dc.onmessage = function (e) { out.push('a got ' + e.data); finished = true; };
        b.ondatachannel = function (e) {
            out.push('b channel ' + e.channel.label);
            e.channel.onmessage = function (m) { out.push('b got ' + m.data); e.channel.send('pong'); };
        };
        b.ontrack = function (e) { out.push('b track ' + e.track.kind + ' ' + e.streams.length); };
        navigator.mediaDevices.getUserMedia({ audio: true }).then(function (s) {
            s.getTracks().forEach(function (t) { a.addTrack(t, s); });
            return a.createOffer();
        }).then(function (o) { return a.setLocalDescription(o); })
          .then(function () { return b.setRemoteDescription(a.localDescription); })
          .then(function () { return b.createAnswer(); })
          .then(function (d) { return b.setLocalDescription(d); })
          .then(function () { out.push(b.signalingState); return a.setRemoteDescription(b.localDescription); })
          .then(function () { out.push(a.signalingState); })
          .catch(fail);
    ");
    for want in ["stable", "b channel main-channel", "a open", "b got ping", "a got pong", "b track audio 1"] {
        assert!(got.split('|').any(|g| g == want), "{want} missing in {got}");
    }
    assert!(!got.contains("fail"), "{got}");
}
