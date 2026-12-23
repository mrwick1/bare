//! A direction change after `addTransceiver` reaches the offer: Teams adds an `inactive` audio transceiver, then gives it the
//! microphone track and sets `sendrecv`.

use bare_rtc::filter::Filter;
use bare_rtc::{Answer, Calls, Cmd, Config, Event, Op};
use std::time::Duration;

fn offer(calls: &Calls, req: u32) -> String {
    calls.send(Cmd::Op { id: 1, req, op: Op::CreateOffer { ice_restart: false } });
    loop {
        match calls.events.recv_timeout(Duration::from_secs(10)).expect("an event within 10 s") {
            Event::Error { error, .. } => panic!("{error}"),
            Event::Reply { req: r, result, .. } if r == req => match result.expect("the offer") {
                Answer::Sdp(_, sdp) => return sdp,
                a => panic!("not an SDP: {a:?}"),
            },
            _ => {}
        }
    }
}

#[test]
fn a_new_direction_changes_the_offer() {
    let calls = Calls::new(Filter { allow_all: true, ..Filter::default() }, || {}).unwrap();
    calls.send(Cmd::Open { id: 1, config: Config { loopback: true, ..Config::default() } });
    calls.send(Cmd::AddTransceiver { id: 1, kind: "audio".into(), direction: "inactive".into(), ssrc: 7, stream: "s".into(), track: "t".into(), remote: false });
    calls.send(Cmd::AddTransceiver { id: 1, kind: "video".into(), direction: "inactive".into(), ssrc: 8, stream: "s".into(), track: "v".into(), remote: false });
    calls.send(Cmd::SetDirection { id: 1, index: 0, direction: "sendrecv".into() });
    let sdp = offer(&calls, 1);
    let audio = sdp.split("m=").nth(1).unwrap();
    assert!(audio.lines().any(|l| l.trim() == "a=sendrecv"), "{sdp}");
    assert!(audio.contains("a=ssrc:7 "), "{sdp}");
    assert!(sdp.split("m=").nth(2).unwrap().lines().any(|l| l.trim() == "a=inactive"), "{sdp}");
    calls.send(Cmd::SetDirection { id: 1, index: 0, direction: "recvonly".into() });
    let sdp = offer(&calls, 2);
    assert!(sdp.split("m=").nth(1).unwrap().lines().any(|l| l.trim() == "a=recvonly"), "{sdp}");
}
