//! A transceiver of each kind and direction that a page can add: Teams adds `inactive` and sending video transceivers that have no track.

use bare_rtc::filter::Filter;
use bare_rtc::{Answer, Calls, Cmd, Config, Event, Op};
use std::time::Duration;

#[test]
fn every_kind_and_direction_makes_a_media_section() {
    let calls = Calls::new(Filter { allow_all: true, ..Filter::default() }, || {}).unwrap();
    calls.send(Cmd::Open { id: 1, config: Config { loopback: true, ..Config::default() } });
    let all = [("audio", "sendrecv"), ("audio", "inactive"), ("audio", "recvonly"), ("video", "inactive"), ("video", "sendrecv"), ("video", "sendonly"), ("video", "recvonly")];
    for (i, (kind, direction)) in all.iter().enumerate() {
        calls.send(Cmd::AddTransceiver { id: 1, kind: kind.to_string(), direction: direction.to_string(), ssrc: 100 + i as u32, stream: "s".into(), track: format!("t{i}"), remote: false });
    }
    calls.send(Cmd::Op { id: 1, req: 1, op: Op::CreateOffer { ice_restart: false } });
    let sdp = loop {
        match calls.events.recv_timeout(Duration::from_secs(10)).expect("an event within 10 s") {
            Event::Error { error, .. } => panic!("{error}"),
            Event::Reply { req: 1, result, .. } => match result.expect("the offer") {
                Answer::Sdp(_, sdp) => break sdp,
                a => panic!("not an SDP: {a:?}"),
            },
            _ => {}
        }
    };
    let got: Vec<(String, String)> = sdp
        .split("m=")
        .skip(1)
        .map(|m| {
            let kind = m.split_whitespace().next().unwrap().to_string();
            let dir = m.lines().find_map(|l| ["a=sendrecv", "a=sendonly", "a=recvonly", "a=inactive"].iter().find(|d| l.trim() == **d)).map_or("?", |d| &d[2..]);
            (kind, dir.to_string())
        })
        .collect();
    assert_eq!(got, all.map(|(k, d)| (k.to_string(), d.to_string())).to_vec(), "{sdp}");
}
