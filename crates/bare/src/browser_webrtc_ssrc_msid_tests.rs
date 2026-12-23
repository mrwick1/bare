//! The `track` event takes its streams from `a=ssrc:N msid:` when the section has no `a=msid:` line, as Chrome does. Teams sends only the
//! ssrc form and finds its receive slot by the stream id.

use crate::browser_fetch_tests::{reply, serve};
use crate::browser_xhr_tests::{browser, js, settle_for};
use std::time::Duration;

#[test]
fn the_track_event_reads_the_ssrc_msid() {
    crate::browser_webrtc::TEST.store(true, std::sync::atomic::Ordering::Relaxed);
    let srv = serve(|_| reply(404, &[], b""));
    let mut b = browser(srv.port);
    b.set_document_url(&format!("http://127.0.0.1:{}/page.html", srv.port)).unwrap();
    js(&mut b, "
        var out = [], a = new RTCPeerConnection(), z = new RTCPeerConnection();
        z.ontrack = function (e) { out.push(e.track.kind + ' ' + e.streams.map(function (s) { return s.id; }).join(',')); };
        a.addTransceiver('video', {direction: 'sendrecv'});
        a.createOffer().then(function (o) {
            var sdp = o.sdp.replace(/\\r\\na=msid:[^\\r\\n]*/g, '').replace(/(\\r\\na=mid:[^\\r\\n]*)/, '$1\\r\\na=ssrc:23002 msid:mainVideo-23002 t1\\r\\na=ssrc:23052 msid:mainVideo-23002 t1');
            return a.setLocalDescription(o).then(function () { return z.setRemoteDescription({type: 'offer', sdp: sdp}); });
        }).catch(function (e) { out.push('fail ' + e); });
    ");
    settle_for(&mut b, Duration::from_millis(1500));
    assert_eq!(js(&mut b, "out.join('|')"), "video mainVideo-23002");
}
