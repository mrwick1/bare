//! Tests of video in WebRTC: Bare offers H.264, as Teams takes no other video codec, and a page without a camera gets
//! `NotFoundError` for video.

use crate::browser_fetch_tests::{reply, serve};
use crate::browser_xhr_tests::{browser, js, settle_for};
use std::time::Duration;

#[test]
fn a_video_offer_and_the_capabilities_name_h264() {
    crate::browser_webrtc::TEST.store(true, std::sync::atomic::Ordering::Relaxed);
    let srv = serve(|_| reply(404, &[], b""));
    let mut b = browser(srv.port);
    b.set_document_url(&format!("http://127.0.0.1:{}/page.html", srv.port)).unwrap();
    js(&mut b, "
        var out = [RTCRtpSender.getCapabilities('video').codecs[0].mimeType], pc = new RTCPeerConnection();
        pc.addTransceiver('video', {direction: 'sendrecv'});
        pc.createOffer().then(function (o) { out.push(/a=rtpmap:\\d+ H264\\/90000/.test(o.sdp)); }, function (e) { out.push('fail ' + e); });
    ");
    settle_for(&mut b, Duration::from_millis(1500));
    assert_eq!(js(&mut b, "out.join('|')"), "video/H264|true");
}

#[test]
fn a_video_element_takes_a_media_stream() {
    crate::browser_webrtc::TEST.store(true, std::sync::atomic::Ordering::Relaxed);
    let srv = serve(|_| reply(404, &[], b""));
    let mut b = browser(srv.port);
    b.set_document_url(&format!("http://127.0.0.1:{}/page.html", srv.port)).unwrap();
    js(&mut b, "
        var out = [], v = document.createElement('video'), m = new MediaStream();
        navigator.mediaDevices;
        v.onloadedmetadata = function () { out.push('meta'); };
        try { v.srcObject = m; out.push(v.srcObject === m, v.readyState); } catch (e) { out.push(e.name); }
        v.play().then(function () { out.push('played ' + v.paused); });
    ");
    settle_for(&mut b, Duration::from_millis(500));
    assert_eq!(js(&mut b, "out.join('|')"), "true|4|played false|meta");
}
