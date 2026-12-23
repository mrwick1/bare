//! A remote video reports its size at its first picture: Teams reads `videoWidth` at `loadedmetadata` and hides a tile of width 0.

use crate::browser_fetch_tests::{reply, serve};
use crate::browser_xhr_tests::{browser, js, settle_for};
use std::time::Duration;

#[test]
fn a_remote_video_waits_for_its_first_picture() {
    crate::browser_webrtc::TEST.store(true, std::sync::atomic::Ordering::Relaxed);
    let srv = serve(|_| reply(404, &[], b""));
    let mut b = browser(srv.port);
    b.set_document_url(&format!("http://127.0.0.1:{}/page.html", srv.port)).unwrap();
    js(&mut b, "
        var out = [], a = new RTCPeerConnection(), z = new RTCPeerConnection(), v = document.createElement('video');
        v.autoplay = true;
        v.onloadstart = function () { out.push('start'); };
        v.onloadedmetadata = function () { out.push('meta ' + v.videoWidth); };
        z.ontrack = function (e) { if (e.track.kind === 'video') v.srcObject = new MediaStream([e.track]); };
        a.addTransceiver('video', {direction: 'sendrecv'});
        a.createOffer().then(function (o) { return a.setLocalDescription(o).then(function () { return z.setRemoteDescription(o); }); })
            .catch(function (e) { out.push('fail ' + e); });
    ");
    settle_for(&mut b, Duration::from_millis(1500));
    assert_eq!(js(&mut b, "out.join('|') + '|' + (v.srcObject ? v.videoWidth : 'none')"), "start|0");
}
