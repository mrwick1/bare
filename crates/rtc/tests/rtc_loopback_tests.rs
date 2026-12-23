//! Two peer connections on one call thread talk over loopback UDP: offer, answer, connect, and audio frames both ways.

use bare_rtc::filter::Filter;
use bare_rtc::{Calls, Cmd, Event, Id, RTCPeerConnectionState, RTCSessionDescription};
use bytes::Bytes;
use std::time::{Duration, Instant};

fn next(calls: &Calls) -> Event {
    let e = calls
        .events
        .recv_timeout(Duration::from_secs(10))
        .expect("an event within 10 s");
    if let Event::Error { id, error } = &e {
        panic!("connection {id}: {error}");
    }
    e
}

fn description(calls: &Calls, want: Id) -> RTCSessionDescription {
    loop {
        if let Event::Description { id, desc } = next(calls) {
            assert_eq!(id, want);
            return *desc;
        }
    }
}

/// Opens connections 1 and 2 with loopback candidates and an audio track each, and runs offer and answer.
fn negotiate(calls: &Calls) {
    for (id, ssrc) in [(1, 1111), (2, 2222)] {
        calls.send(Cmd::Open { id, loopback: true });
        calls.send(Cmd::AddAudio { id, ssrc });
    }
    calls.send(Cmd::CreateOffer { id: 1 });
    let offer = description(calls, 1);
    calls.send(Cmd::SetLocal {
        id: 1,
        desc: offer.clone(),
    });
    calls.send(Cmd::SetRemote { id: 2, desc: offer });
    calls.send(Cmd::CreateAnswer { id: 2 });
    let answer = description(calls, 2);
    calls.send(Cmd::SetLocal {
        id: 2,
        desc: answer.clone(),
    });
    calls.send(Cmd::SetRemote {
        id: 1,
        desc: answer,
    });
}

#[test]
fn two_peers_connect_and_send_audio_both_ways() {
    let calls = Calls::new(Filter {
        allow_all: true,
        ..Filter::default()
    })
    .unwrap();
    negotiate(&calls);
    let mut connected = [false; 2];
    while connected != [true; 2] {
        match next(&calls) {
            Event::State {
                state: RTCPeerConnectionState::Failed,
                id,
            } => panic!("connection {id} failed"),
            Event::State {
                state: RTCPeerConnectionState::Connected,
                id,
            } => connected[id as usize - 1] = true,
            _ => {}
        }
    }
    for seq in 0..50u16 {
        for id in [1, 2] {
            calls.send(Cmd::SendRtp {
                id,
                seq,
                ts: seq as u32 * 960,
                payload: Bytes::from_static(&[0x5a; 120]),
            });
        }
    }
    let mut got = [0; 2];
    while got != [50; 2] {
        if let Event::Rtp { id, len } = next(&calls) {
            assert_eq!(len, 120);
            got[id as usize - 1] += 1;
        }
    }
    calls.send(Cmd::Close { id: 1 });
    calls.send(Cmd::Close { id: 2 });
}

#[test]
fn the_filter_keeps_loopback_packets_away_from_ice() {
    // Without `allow_all`, every datagram comes from 127.0.0.1, a refused address, so ICE never sees a check.
    let calls = Calls::new(Filter::default()).unwrap();
    negotiate(&calls);
    let end = Instant::now() + Duration::from_secs(2);
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match calls.events.recv_timeout(left) {
            Ok(Event::State {
                state: RTCPeerConnectionState::Connected,
                id,
            }) => panic!("connection {id} connected through a refused address"),
            Ok(Event::Error { id, error }) => panic!("connection {id}: {error}"),
            _ => {}
        }
    }
}
