//! Tests of `RTCRtpTransceiver.direction` after `addTransceiver`: the next offer carries it. Teams adds an `inactive` audio
//! transceiver, then sets `sendrecv`.

use crate::browser_fetch_tests::{reply, serve};
use crate::browser_xhr_tests::{browser, js, settle_for};
use std::time::Duration;

#[test]
fn a_set_direction_reaches_the_offer() {
    crate::browser_webrtc::TEST.store(true, std::sync::atomic::Ordering::Relaxed);
    let srv = serve(|_| reply(404, &[], b""));
    let mut b = browser(srv.port);
    b.set_document_url(&format!("http://127.0.0.1:{}/page.html", srv.port)).unwrap();
    js(&mut b, "
        var out = [], pc = new RTCPeerConnection(), t = pc.addTransceiver('audio', {direction: 'inactive'});
        function dir(sdp) { return sdp.split('m=')[1].split(String.fromCharCode(13, 10)).filter(function (l) { return /^a=(sendrecv|sendonly|recvonly|inactive)$/.test(l); })[0]; }
        t.direction = 'sendrecv';
        pc.createOffer().then(function (o) { out.push(dir(o.sdp)); t.direction = 'recvonly'; return pc.createOffer(); })
          .then(function (o) { out.push(dir(o.sdp)); }, function (e) { out.push('fail ' + e); });
    ");
    settle_for(&mut b, Duration::from_millis(1500));
    assert_eq!(js(&mut b, "out.join('|')"), "a=sendrecv|a=recvonly");
}
