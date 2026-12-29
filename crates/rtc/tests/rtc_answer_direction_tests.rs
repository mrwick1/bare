//! The answerer sends on a section of the remote offer: Teams joins a guest with an offer, then gives the transceiver of that
//! section the camera track and sets `sendrecv`. The answer must say `sendrecv`, or the Teams server ends the call.

use bare_rtc::filter::Filter;
use bare_rtc::{Answer, Calls, Cmd, Config, Event, Op};
use std::time::Duration;

fn ask(calls: &Calls, id: u32, req: u32, op: Op) -> Option<String> {
    calls.send(Cmd::Op { id, req, op });
    loop {
        match calls.events.recv_timeout(Duration::from_secs(10)).expect("an event within 10 s") {
            Event::Error { error, .. } => panic!("{error}"),
            Event::Reply { req: r, result, .. } if r == req => match result.expect("the reply") {
                Answer::Sdp(_, sdp) => return Some(sdp),
                Answer::Done => return None,
                Answer::Stats(_) => panic!("unexpected stats reply"),
            },
            _ => {}
        }
    }
}

#[test]
fn the_answer_sends_on_a_section_of_the_offer() {
    let calls = Calls::new(Filter { allow_all: true, ..Filter::default() }, || {}).unwrap();
    for id in [1, 2] {
        calls.send(Cmd::Open { id, config: Config { loopback: true, ..Config::default() } });
    }
    calls.send(Cmd::AddTransceiver { id: 1, kind: "video".into(), direction: "sendrecv".into(), ssrc: 8, stream: "s".into(), track: "v".into(), remote: false });
    let offer = ask(&calls, 1, 1, Op::CreateOffer { ice_restart: false }).unwrap();
    ask(&calls, 1, 2, Op::SetLocal { kind: "offer".into(), sdp: offer.clone() });
    ask(&calls, 2, 3, Op::SetRemote { kind: "offer".into(), sdp: offer });
    // The page makes its transceiver for the offer's section after the remote description, as `bind` does.
    calls.send(Cmd::AddTransceiver { id: 2, kind: "video".into(), direction: "recvonly".into(), ssrc: 9, stream: "g".into(), track: "c".into(), remote: true });
    calls.send(Cmd::SetDirection { id: 2, index: 0, direction: "sendrecv".into() });
    let answer = ask(&calls, 2, 4, Op::CreateAnswer).unwrap();
    let video = answer.split("m=").nth(1).unwrap();
    assert!(video.lines().any(|l| l.trim() == "a=sendrecv"), "{answer}");
    assert_eq!(answer.matches("m=").count(), 1, "{answer}");
}

#[test]
fn simulcast_in_the_offer_is_dropped() {
    // Teams offers `a=ssrc` lines and `a=simulcast:recv` in one section, then sends the plain SSRC with no rid. With the simulcast
    // lines, `rtc` waits for rid packets and drops the stream. Bare sends one layer, so the answer has no simulcast.
    let calls = Calls::new(Filter { allow_all: true, ..Filter::default() }, || {}).unwrap();
    for id in [1, 2] {
        calls.send(Cmd::Open { id, config: Config { loopback: true, ..Config::default() } });
    }
    calls.send(Cmd::AddTransceiver { id: 1, kind: "video".into(), direction: "sendrecv".into(), ssrc: 8, stream: "s".into(), track: "v".into(), remote: false });
    let offer = ask(&calls, 1, 1, Op::CreateOffer { ice_restart: false }).unwrap();
    ask(&calls, 1, 2, Op::SetLocal { kind: "offer".into(), sdp: offer.clone() });
    let offer = offer.replace("a=mid:0\r\n", "a=mid:0\r\na=rid:1 recv\r\na=rid:2 recv\r\na=simulcast:recv 1;2\r\n");
    assert!(offer.contains("a=simulcast:recv"), "{offer}");
    ask(&calls, 2, 3, Op::SetRemote { kind: "offer".into(), sdp: offer });
    calls.send(Cmd::AddTransceiver { id: 2, kind: "video".into(), direction: "sendrecv".into(), ssrc: 9, stream: "g".into(), track: "c".into(), remote: true });
    let answer = ask(&calls, 2, 4, Op::CreateAnswer).unwrap();
    assert!(!answer.contains("a=simulcast") && !answer.contains("a=rid:"), "{answer}");
}
