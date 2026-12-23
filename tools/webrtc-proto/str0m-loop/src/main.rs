//! A 1:1 audio call between two `str0m` peers over loopback UDP. Each peer runs on its own thread with a blocking socket.
//! Each peer sends one 120-byte packet every 20 ms (an Opus frame) for `SECS` seconds after it connects.
//! Prints: connect time, packets sent and received per peer.

use std::net::UdpSocket;
use std::time::{Duration, Instant};
use str0m::change::SdpOffer;
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc};

fn secs() -> u64 {
    std::env::var("SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(30)
}

fn peer() -> (Rtc, UdpSocket) {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut rtc = Rtc::builder().clear_codecs().enable_opus(true, false).build(Instant::now());
    rtc.add_local_candidate(Candidate::host(socket.local_addr().unwrap(), "udp").unwrap()).unwrap();
    (rtc, socket)
}

fn run(name: &'static str, mut rtc: Rtc, socket: UdpSocket, mut mid: Option<Mid>, start: Instant) -> String {
    let local = socket.local_addr().unwrap();
    let mut buf = vec![0u8; 2000];
    let (mut connected, mut sent, mut got) = (None::<Instant>, 0u64, 0u64);
    let mut next_send = Instant::now();
    let frame = [0x5au8; 120];
    let mut ts = 0u64;
    loop {
        let timeout = loop {
            match rtc.poll_output().unwrap() {
                Output::Timeout(t) => break t,
                Output::Transmit(t) => {
                    socket.send_to(&t.contents, t.destination).unwrap();
                }
                Output::Event(e) => match e {
                    Event::Connected => connected = Some(Instant::now()),
                    Event::MediaAdded(m) => mid = mid.or(Some(m.mid)),
                    Event::MediaData(_) => got += 1,
                    Event::IceConnectionStateChange(IceConnectionState::Disconnected) => return format!("{name}: disconnected"),
                    _ => {}
                },
            }
        };
        let now = Instant::now();
        if let Some(c) = connected {
            if now.duration_since(c) > Duration::from_secs(secs()) {
                return format!("{name}: connect_ms={} sent={sent} got={got}", c.duration_since(start).as_millis());
            }
            if now >= next_send && let Some(m) = mid && let Some(w) = rtc.writer(m) {
                let pt = w.payload_params().find(|p| p.spec().codec == Codec::Opus).map(|p| p.pt()).unwrap();
                w.write(pt, now, MediaTime::new(ts, Frequency::FORTY_EIGHT_KHZ), &frame[..]).unwrap();
                ts += 960;
                sent += 1;
                next_send += Duration::from_millis(20);
                continue;
            }
        }
        let wake = if connected.is_some() { timeout.min(next_send) } else { timeout };
        socket.set_read_timeout(Some(wake.saturating_duration_since(now).max(Duration::from_millis(1)))).unwrap();
        match socket.recv_from(&mut buf) {
            Ok((n, source)) => {
                let input = Input::Receive(Instant::now(), Receive::new(Protocol::Udp, source, local, &buf[..n]).unwrap());
                rtc.handle_input(input).unwrap();
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                rtc.handle_input(Input::Timeout(Instant::now())).unwrap();
            }
            Err(e) => panic!("{e}"),
        }
    }
}

fn main() {
    let start = Instant::now();
    let (mut a, sa) = peer();
    let (mut b, sb) = peer();
    let mut change = a.sdp_api();
    let mid = change.add_media(MediaKind::Audio, Direction::SendRecv, None, None, None);
    let (offer, pending) = change.apply().unwrap();
    let offer = SdpOffer::from_sdp_string(&offer.to_sdp_string()).unwrap();
    let answer = b.sdp_api().accept_offer(offer).unwrap();
    a.sdp_api().accept_answer(pending, answer).unwrap();
    let ta = std::thread::spawn(move || run("offerer", a, sa, Some(mid), start));
    let tb = std::thread::spawn(move || run("answerer", b, sb, None, start));
    println!("{}\n{}\npeak_kib={}", ta.join().unwrap(), tb.join().unwrap(), peak_kib());
}

/// The peak resident memory of the process (`VmHWM`), in KiB.
fn peak_kib() -> String {
    std::fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with("VmHWM")).unwrap_or("").split_whitespace().nth(1).unwrap_or("?").to_string()
}
