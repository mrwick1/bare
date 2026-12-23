//! Two peer connections on one call thread talk over loopback UDP: offer, answer, connect, audio frames both ways and a data
//! channel.

use bare_rtc::filter::Filter;
use bare_rtc::{Answer, Calls, Cmd, Config, Event, Id, Op};
use bytes::Bytes;
use std::time::{Duration, Instant};

fn next(calls: &Calls) -> Event {
    let e = calls.events.recv_timeout(Duration::from_secs(10)).expect("an event within 10 s");
    if let Event::Error { id, error } = &e {
        panic!("connection {id}: {error}");
    }
    e
}

/// Sends one request and waits for its reply. Other events that come first are kept in `seen`.
fn ask(calls: &Calls, id: Id, req: u32, op: Op, seen: &mut Vec<Event>) -> Answer {
    calls.send(Cmd::Op { id, req, op });
    loop {
        match next(calls) {
            Event::Reply { id: i, req: r, result } if i == id && r == req => return result.expect("request succeeds"),
            e => seen.push(e),
        }
    }
}

fn sdp(a: Answer) -> (String, String) {
    match a {
        Answer::Sdp(kind, sdp) => (kind, sdp),
        a => panic!("not an SDP: {a:?}"),
    }
}

/// Opens connections 1 and 2 with loopback candidates and an audio transceiver each. Connection 1 also makes a data channel.
/// Runs offer and answer, and gives each side's candidates to the other side.
fn negotiate(calls: &Calls) -> Vec<Event> {
    let mut seen = Vec::new();
    for (id, ssrc) in [(1, 1111), (2, 2222)] {
        calls.send(Cmd::Open { id, config: Config { loopback: true, ..Config::default() } });
        calls.send(Cmd::AddTransceiver { id, kind: "audio".into(), direction: "sendrecv".into(), ssrc, stream: "s".into(), track: format!("t{id}"), remote: false });
    }
    calls.send(Cmd::CreateChannel { id: 1, dc: 7, label: "main-channel".into(), ordered: true, max_retransmits: None, max_packet_life_time: None, protocol: String::new(), negotiated: None });
    let (kind, offer) = sdp(ask(calls, 1, 1, Op::CreateOffer { ice_restart: false }, &mut seen));
    assert_eq!(kind, "offer");
    // The page may pass back the same text, as most pages do.
    ask(calls, 1, 2, Op::SetLocal { kind: kind.clone(), sdp: offer.clone() }, &mut seen);
    ask(calls, 2, 3, Op::SetRemote { kind, sdp: offer }, &mut seen);
    let (kind, answer) = sdp(ask(calls, 2, 4, Op::CreateAnswer, &mut seen));
    assert_eq!(kind, "answer");
    // An empty SDP means "the last one made", as `setLocalDescription()` with no argument does.
    ask(calls, 2, 5, Op::SetLocal { kind: kind.clone(), sdp: String::new() }, &mut seen);
    ask(calls, 1, 6, Op::SetRemote { kind, sdp: answer }, &mut seen);
    seen
}

/// Passes each gathered candidate to the other connection. Returns the events that are not candidates.
fn trade(calls: &Calls, e: Event, req: &mut u32, rest: &mut Vec<Event>) {
    match e {
        Event::Candidate { id, candidate: Some(c) } => {
            *req += 1;
            ask(calls, 3 - id, *req, Op::AddCandidate(c), rest);
        }
        e => rest.push(e),
    }
}

#[test]
fn two_peers_connect_and_send_audio_and_data_both_ways() {
    let calls = Calls::new(Filter { allow_all: true, ..Filter::default() }, || {}).unwrap();
    let mut queue = negotiate(&calls);
    let mut req = 100;
    let mut connected = [false; 2];
    let mut opened = [false; 2];
    let mut chan = [None; 2];
    while connected != [true; 2] || opened != [true; 2] {
        let e = if queue.is_empty() { next(&calls) } else { queue.remove(0) };
        let mut rest = Vec::new();
        trade(&calls, e, &mut req, &mut rest);
        for e in rest {
            match e {
                Event::State { id, kind: "connection", state } if state == "failed" => panic!("connection {id} failed"),
                Event::State { id, kind: "connection", state } if state == "connected" => connected[id as usize - 1] = true,
                Event::Channel { id, dc, chan: c, label, .. } => {
                    assert_eq!(label, "main-channel");
                    assert_eq!(dc, if id == 1 { Some(7) } else { None });
                    chan[id as usize - 1] = Some(c);
                }
                Event::ChannelOpen { id, .. } => opened[id as usize - 1] = true,
                Event::Candidate { .. } => queue.push(e),
                _ => {}
            }
        }
    }
    for seq in 0..50u16 {
        for id in [1, 2] {
            calls.send(Cmd::SendRtp { id, seq, ts: seq as u32 * 960, payload: Bytes::from_static(&[0x5a; 120]) });
        }
    }
    for id in [1, 2] {
        calls.send(Cmd::ChannelSend { id, dc: chan[id as usize - 1].unwrap() as u32, data: format!("hi from {id}").into_bytes(), text: true });
    }
    let mut got = [0; 2];
    let mut msgs = [false; 2];
    while got != [50; 2] || msgs != [true; 2] {
        match next(&calls) {
            Event::Rtp { id, len } => {
                assert_eq!(len, 120);
                got[id as usize - 1] += 1;
            }
            Event::ChannelMessage { id, data, text, .. } => {
                assert!(text);
                assert_eq!(String::from_utf8(data).unwrap(), format!("hi from {}", 3 - id));
                msgs[id as usize - 1] = true;
            }
            _ => {}
        }
    }
    calls.send(Cmd::Close { id: 1 });
    calls.send(Cmd::Close { id: 2 });
}

#[test]
fn an_edited_offer_that_changes_ice_is_refused() {
    let calls = Calls::new(Filter { allow_all: true, ..Filter::default() }, || {}).unwrap();
    calls.send(Cmd::Open { id: 1, config: Config { loopback: true, ..Config::default() } });
    calls.send(Cmd::AddTransceiver { id: 1, kind: "audio".into(), direction: "sendrecv".into(), ssrc: 1, stream: "s".into(), track: "t".into(), remote: false });
    let mut seen = Vec::new();
    let (kind, offer) = sdp(ask(&calls, 1, 1, Op::CreateOffer { ice_restart: false }, &mut seen));
    let edited: String = offer.lines().map(|l| if l.starts_with("a=ice-pwd:") { "a=ice-pwd:changedchangedchangedchanged\r\n".to_owned() } else { format!("{l}\r\n") }).collect();
    calls.send(Cmd::Op { id: 1, req: 2, op: Op::SetLocal { kind: kind.clone(), sdp: edited } });
    loop {
        if let Event::Reply { req: 2, result, .. } = next(&calls) {
            assert!(result.unwrap_err().starts_with("InvalidModificationError"));
            break;
        }
    }
    // A codec edit keeps ICE, DTLS and the media sections: allowed.
    let edited = offer.replace("useinbandfec=1", "useinbandfec=1;stereo=1");
    assert!(matches!(ask(&calls, 1, 3, Op::SetLocal { kind, sdp: edited }, &mut seen), Answer::Done));
}

#[test]
fn the_filter_keeps_loopback_packets_away_from_ice() {
    // Without `allow_all`, every datagram comes from 127.0.0.1, a refused address, so ICE never sees a check.
    let calls = Calls::new(Filter::default(), || {}).unwrap();
    negotiate(&calls);
    let end = Instant::now() + Duration::from_secs(2);
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match calls.events.recv_timeout(left) {
            Ok(Event::Candidate { id, candidate: Some(c) }) => {
                // The refused candidate is dropped with no error.
                calls.send(Cmd::Op { id: 3 - id, req: 0, op: Op::AddCandidate(c) });
            }
            Ok(Event::State { id, kind: "connection", state }) if state == "connected" => panic!("connection {id} connected through a refused address"),
            Ok(Event::Error { id, error }) => panic!("connection {id}: {error}"),
            _ => {}
        }
    }
}
