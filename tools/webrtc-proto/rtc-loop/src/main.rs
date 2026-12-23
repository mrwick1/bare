//! A 1:1 audio call between two `rtc` peers over loopback UDP, with the same loop and traffic as `str0m-loop`. Each peer runs on
//! its own thread with a blocking socket and sends one 120-byte packet every 20 ms for `SECS` seconds after it connects.

use bytes::{Bytes, BytesMut};
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::RTCConfigurationBuilder;
use rtc::peer_connection::configuration::media_engine::{MIME_TYPE_OPUS, MediaEngine};
use rtc::peer_connection::event::RTCPeerConnectionEvent;
use rtc::peer_connection::message::RTCMessage;
use rtc::peer_connection::state::RTCPeerConnectionState;
use rtc::peer_connection::transport::{CandidateConfig, CandidateHostConfig, RTCIceCandidate};
use rtc::peer_connection::{RTCPeerConnection, RTCPeerConnectionBuilder};
use rtc::rtp;
use rtc::rtp_transceiver::RTCRtpSenderId;
use rtc::rtp_transceiver::rtp_sender::{RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind};
use rtc::sansio::Protocol;
use rtc::shared::{TaggedBytesMut, TransportContext, TransportProtocol};
use std::net::UdpSocket;
use std::time::{Duration, Instant};

fn secs() -> u64 {
    std::env::var("SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(30)
}

fn opus() -> RTCRtpCodec {
    RTCRtpCodec { mime_type: MIME_TYPE_OPUS.to_owned(), clock_rate: 48000, channels: 2, sdp_fmtp_line: "minptime=10;useinbandfec=1".to_owned(), rtcp_feedback: vec![] }
}

fn peer(ssrc: u32) -> (RTCPeerConnection, UdpSocket, RTCRtpSenderId) {
    let mut me = MediaEngine::default();
    me.register_codec(RTCRtpCodecParameters { rtp_codec: opus(), payload_type: 111, ..Default::default() }, RtpCodecKind::Audio).unwrap();
    // `RTCP=1` adds the default interceptors (NACK, TWCC, RTCP reports), as a browser call has.
    let mut reg = rtc::interceptor::Registry::new();
    if std::env::var("RTCP").as_deref() == Ok("1") {
        reg = rtc::peer_connection::configuration::interceptor_registry::register_default_interceptors(reg, &mut me).unwrap();
    }
    let mut pc = RTCPeerConnectionBuilder::new().with_configuration(RTCConfigurationBuilder::new().build()).with_media_engine(me).with_interceptor_registry(reg).build(Instant::now()).unwrap();
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = socket.local_addr().unwrap();
    let c = CandidateHostConfig {
        base_config: CandidateConfig { network: "udp".to_owned(), address: addr.ip().to_string(), port: addr.port(), component: 1, ..Default::default() },
        ..Default::default()
    }
    .new_candidate_host()
    .unwrap();
    pc.add_local_candidate(RTCIceCandidate::from(&c).to_json().unwrap()).unwrap();
    let enc = RTCRtpEncodingParameters { rtp_coding_parameters: RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() }, codec: opus(), ..Default::default() };
    let sender = pc.add_track(MediaStreamTrack::new("s".to_owned(), format!("a{ssrc}"), "audio".to_owned(), RtpCodecKind::Audio, vec![enc])).unwrap();
    (pc, socket, sender)
}

fn run(name: &'static str, mut pc: RTCPeerConnection, socket: UdpSocket, sender: RTCRtpSenderId, ssrc: u32, start: Instant) -> String {
    let local = socket.local_addr().unwrap();
    let mut buf = vec![0u8; 2000];
    let (mut connected, mut sent, mut got) = (None::<Instant>, 0u64, 0u64);
    let mut next_send = Instant::now();
    let mut seq = 0u16;
    loop {
        while let Some(m) = pc.poll_write() {
            socket.send_to(&m.message, m.transport.peer_addr).unwrap();
        }
        while let Some(e) = pc.poll_event() {
            if let RTCPeerConnectionEvent::OnConnectionStateChangeEvent(s) = e {
                assert!(s != RTCPeerConnectionState::Failed, "{name} failed");
                if s == RTCPeerConnectionState::Connected {
                    connected = Some(Instant::now());
                }
            }
        }
        while let Some(m) = pc.poll_read() {
            if let RTCMessage::RtpPacket(..) = m.message {
                got += 1;
            }
        }
        let now = Instant::now();
        if let Some(c) = connected {
            if now.duration_since(c) > Duration::from_secs(secs()) {
                return format!("{name}: connect_ms={} sent={sent} got={got}", c.duration_since(start).as_millis());
            }
            if now >= next_send {
                let mut s = pc.rtp_sender(sender).unwrap();
                seq = seq.wrapping_add(1);
                let header = rtp::header::Header { version: 2, payload_type: 111, sequence_number: seq, timestamp: seq as u32 * 960, ssrc, ..Default::default() };
                s.write_rtp(now, rtp::packet::Packet { header, payload: Bytes::from_static(&[0x5a; 120]) }).unwrap();
                sent += 1;
                next_send += Duration::from_millis(20);
                continue;
            }
        }
        let mut wake = pc.poll_timeout().unwrap_or(now + Duration::from_millis(100));
        if connected.is_some() {
            wake = wake.min(next_send);
        }
        socket.set_read_timeout(Some(wake.saturating_duration_since(now).max(Duration::from_millis(1)))).unwrap();
        match socket.recv_from(&mut buf) {
            Ok((n, peer_addr)) => {
                let t = TransportContext { local_addr: local, peer_addr, ecn: None, transport_protocol: TransportProtocol::UDP };
                pc.handle_read(TaggedBytesMut { now: Instant::now(), transport: t, message: BytesMut::from(&buf[..n]) }).unwrap();
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => pc.handle_timeout(Instant::now()).unwrap(),
            Err(e) => panic!("{e}"),
        }
    }
}

fn main() {
    let start = Instant::now();
    let (mut a, sa, ida) = peer(1111);
    let (mut b, sb, idb) = peer(2222);
    let now = Instant::now();
    let offer = a.create_offer(None).unwrap();
    a.set_local_description(now, offer.clone()).unwrap();
    b.set_remote_description(now, offer).unwrap();
    let answer = b.create_answer(None).unwrap();
    b.set_local_description(now, answer.clone()).unwrap();
    a.set_remote_description(now, answer).unwrap();
    let ta = std::thread::spawn(move || run("offerer", a, sa, ida, 1111, start));
    let tb = std::thread::spawn(move || run("answerer", b, sb, idb, 2222, start));
    println!("{}\n{}\npeak_kib={}", ta.join().unwrap(), tb.join().unwrap(), peak_kib());
}

/// The peak resident memory of the process (`VmHWM`), in KiB.
fn peak_kib() -> String {
    std::fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with("VmHWM")).unwrap_or("").split_whitespace().nth(1).unwrap_or("?").to_string()
}
