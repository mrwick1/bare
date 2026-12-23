//! WebRTC calls (`docs/internal/design-webrtc.md`). One call thread per process owns every `rtc` peer connection and its
//! sockets. It sleeps in one blocking `poll()` on all sockets and a wake socket, with the timeout set to the next timer of any
//! connection. The page side sends [`Cmd`] messages and reads [`Event`] messages; it never sees a packet.
//!
//! Step 1 of the design: the thread, the messages, a loopback host candidate for tests, and the address filter where packets
//! and remote candidates reach `rtc`. Gathering, TURN, audio and Opus come in later steps.

pub mod audio;
pub mod filter;
pub mod opus;
pub mod ring;

use bytes::{Bytes, BytesMut};
use filter::Filter;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::RTCConfigurationBuilder;
use rtc::peer_connection::configuration::media_engine::{MIME_TYPE_OPUS, MediaEngine};
use rtc::peer_connection::event::RTCPeerConnectionEvent;
use rtc::peer_connection::message::RTCMessage;
use rtc::peer_connection::transport::{CandidateConfig, CandidateHostConfig, RTCIceCandidate};
use rtc::peer_connection::{RTCPeerConnection, RTCPeerConnectionBuilder};
use rtc::rtp_transceiver::RTCRtpSenderId;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters,
    RtpCodecKind,
};
use rtc::sansio::Protocol;
use rtc::shared::{TaggedBytesMut, TransportContext, TransportProtocol};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::net::{IpAddr, UdpSocket};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::Instant;

pub use rtc::peer_connection::sdp::RTCSessionDescription;
pub use rtc::peer_connection::state::RTCPeerConnectionState;
pub use rtc::peer_connection::transport::RTCIceCandidateInit;

/// A peer connection, named by the page side.
pub type Id = u32;

/// The Opus payload type that Bare offers.
const OPUS_PT: u8 = 111;

/// A command from the page side to the call thread.
pub enum Cmd {
    /// A new peer connection. `loopback`: tests only, one host candidate on 127.0.0.1.
    Open {
        id: Id,
        loopback: bool,
    },
    /// Add an Opus audio track that sends with `ssrc`.
    AddAudio {
        id: Id,
        ssrc: u32,
    },
    CreateOffer {
        id: Id,
    },
    CreateAnswer {
        id: Id,
    },
    SetLocal {
        id: Id,
        desc: RTCSessionDescription,
    },
    SetRemote {
        id: Id,
        desc: RTCSessionDescription,
    },
    AddCandidate {
        id: Id,
        init: RTCIceCandidateInit,
    },
    /// Send one encoded audio frame on the first audio track.
    SendRtp {
        id: Id,
        seq: u16,
        ts: u32,
        payload: Bytes,
    },
    /// The user allowed (or revoked) the microphone: private addresses pass the filter.
    Permit(bool),
    Close {
        id: Id,
    },
}

/// An event from the call thread to the page side.
#[derive(Debug)]
pub enum Event {
    /// The result of `CreateOffer` or `CreateAnswer`.
    Description {
        id: Id,
        desc: Box<RTCSessionDescription>,
    },
    Candidate {
        id: Id,
        init: RTCIceCandidateInit,
    },
    State {
        id: Id,
        state: RTCPeerConnectionState,
    },
    /// An RTP packet arrived, with this payload size.
    Rtp {
        id: Id,
        len: usize,
    },
    Error {
        id: Id,
        error: String,
    },
}

/// The page side's handle to the call thread. Dropping it ends the thread.
pub struct Calls {
    tx: Option<Sender<Cmd>>,
    wake: UdpSocket,
    pub events: Receiver<Event>,
    thread: Option<JoinHandle<()>>,
}

impl Calls {
    pub fn new(filter: Filter) -> std::io::Result<Calls> {
        // A UDP socket connected to itself is the wake socket: it works the same on every OS that has `poll`.
        let rx_wake = UdpSocket::bind("127.0.0.1:0")?;
        rx_wake.connect(rx_wake.local_addr()?)?;
        rx_wake.set_nonblocking(true)?;
        let wake = rx_wake.try_clone()?;
        let (tx, rx) = mpsc::channel();
        let (etx, events) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("bare-call".into())
            .spawn(move || {
                CallThread {
                    rx,
                    wake: rx_wake,
                    events: etx,
                    filter,
                    conns: Vec::new(),
                }
                .run()
            })?;
        Ok(Calls {
            tx: Some(tx),
            wake,
            events,
            thread: Some(thread),
        })
    }

    pub fn send(&self, cmd: Cmd) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd);
            let _ = self.wake.send(&[0]);
        }
    }
}

impl Drop for Calls {
    fn drop(&mut self) {
        self.tx = None;
        let _ = self.wake.send(&[0]);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Conn {
    id: Id,
    pc: RTCPeerConnection,
    socket: Option<UdpSocket>,
    senders: Vec<RTCRtpSenderId>,
}

struct CallThread {
    rx: Receiver<Cmd>,
    wake: UdpSocket,
    events: Sender<Event>,
    filter: Filter,
    conns: Vec<Conn>,
}

fn opus() -> RTCRtpCodec {
    RTCRtpCodec {
        mime_type: MIME_TYPE_OPUS.to_owned(),
        clock_rate: 48000,
        channels: 2,
        sdp_fmtp_line: "minptime=10;useinbandfec=1".to_owned(),
        rtcp_feedback: vec![],
    }
}

/// The address in a candidate line (`candidate:<foundation> <component> <transport> <priority> <address> <port> typ ...`).
/// `None` for a name (mDNS `.local`): Bare does not resolve those.
fn candidate_ip(line: &str) -> Option<IpAddr> {
    line.trim_start_matches("candidate:")
        .split_whitespace()
        .nth(4)?
        .parse()
        .ok()
}

impl CallThread {
    fn run(mut self) {
        let mut buf = vec![0u8; 2048];
        loop {
            loop {
                match self.rx.try_recv() {
                    Ok(cmd) => self.command(cmd),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            while self.wake.recv(&mut buf).is_ok() {}
            for i in 0..self.conns.len() {
                self.flush(i);
            }
            let now = Instant::now();
            let next = self
                .conns
                .iter_mut()
                .filter_map(|c| c.pc.poll_timeout())
                .min();
            let timeout = next.map(|t| {
                let d = t.saturating_duration_since(now);
                Timespec {
                    tv_sec: d.as_secs() as _,
                    tv_nsec: d.subsec_nanos() as _,
                }
            });
            let ready: Vec<bool> = {
                let mut fds = vec![PollFd::new(&self.wake, PollFlags::IN)];
                let socks: Vec<&UdpSocket> = self
                    .conns
                    .iter()
                    .filter_map(|c| c.socket.as_ref())
                    .collect();
                fds.extend(socks.iter().map(|s| PollFd::new(*s, PollFlags::IN)));
                match poll(&mut fds, timeout.as_ref()) {
                    Ok(_) | Err(rustix::io::Errno::INTR) => {}
                    Err(e) => panic!("call thread poll: {e}"),
                }
                fds[1..].iter().map(|f| !f.revents().is_empty()).collect()
            };
            let mut k = 0;
            for i in 0..self.conns.len() {
                if self.conns[i].socket.is_some() {
                    if ready[k] {
                        self.read(i, &mut buf);
                    }
                    k += 1;
                }
            }
            let now = Instant::now();
            for i in 0..self.conns.len() {
                if self.conns[i].pc.poll_timeout().is_some_and(|t| t <= now) {
                    let r = self.conns[i].pc.handle_timeout(now);
                    self.report(i, r);
                }
            }
        }
    }

    fn find(&self, id: Id) -> Option<usize> {
        self.conns.iter().position(|c| c.id == id)
    }

    fn error(&self, id: Id, error: String) {
        let _ = self.events.send(Event::Error { id, error });
    }

    fn report<T, E: std::fmt::Display>(&self, i: usize, r: Result<T, E>) -> Option<T> {
        r.map_err(|e| self.error(self.conns[i].id, e.to_string()))
            .ok()
    }

    fn command(&mut self, cmd: Cmd) {
        let now = Instant::now();
        let id = match &cmd {
            Cmd::Permit(p) => {
                self.filter.permitted = *p;
                return;
            }
            Cmd::Open { id, loopback } => {
                match open(*loopback) {
                    Ok((pc, socket)) => self.conns.push(Conn {
                        id: *id,
                        pc,
                        socket,
                        senders: Vec::new(),
                    }),
                    Err(e) => self.error(*id, e),
                }
                return;
            }
            Cmd::AddAudio { id, .. }
            | Cmd::CreateOffer { id }
            | Cmd::CreateAnswer { id }
            | Cmd::SetLocal { id, .. }
            | Cmd::SetRemote { id, .. }
            | Cmd::AddCandidate { id, .. }
            | Cmd::SendRtp { id, .. }
            | Cmd::Close { id } => *id,
        };
        let Some(i) = self.find(id) else {
            return self.error(id, "no such connection".into());
        };
        let c = &mut self.conns[i];
        let r: Result<(), String> = match cmd {
            Cmd::AddAudio { ssrc, .. } => {
                let enc = RTCRtpEncodingParameters {
                    rtp_coding_parameters: RTCRtpCodingParameters {
                        ssrc: Some(ssrc),
                        ..Default::default()
                    },
                    codec: opus(),
                    ..Default::default()
                };
                let track = MediaStreamTrack::new(
                    format!("s{id}"),
                    format!("a{ssrc}"),
                    "audio".to_owned(),
                    RtpCodecKind::Audio,
                    vec![enc],
                );
                c.pc.add_track(track)
                    .map(|s| c.senders.push(s))
                    .map_err(|e| e.to_string())
            }
            Cmd::CreateOffer { .. } => {
                c.pc.create_offer(None)
                    .map(|desc| {
                        drop(self.events.send(Event::Description {
                            id,
                            desc: Box::new(desc),
                        }))
                    })
                    .map_err(|e| e.to_string())
            }
            Cmd::CreateAnswer { .. } => {
                c.pc.create_answer(None)
                    .map(|desc| {
                        drop(self.events.send(Event::Description {
                            id,
                            desc: Box::new(desc),
                        }))
                    })
                    .map_err(|e| e.to_string())
            }
            Cmd::SetLocal { desc, .. } => {
                c.pc.set_local_description(now, desc)
                    .map_err(|e| e.to_string())
            }
            Cmd::SetRemote { desc, .. } => {
                c.pc.set_remote_description(now, desc)
                    .map_err(|e| e.to_string())
            }
            Cmd::AddCandidate { init, .. } => match candidate_ip(&init.candidate) {
                Some(ip) if self.filter.allows(ip) => {
                    c.pc.add_remote_candidate(init).map_err(|e| e.to_string())
                }
                // A refused candidate is dropped without an error, as a browser drops an unreachable one.
                _ => Ok(()),
            },
            Cmd::SendRtp {
                seq, ts, payload, ..
            } => match c.senders.first().and_then(|s| c.pc.rtp_sender(*s)) {
                Some(mut s) => {
                    let ssrc = s
                        .get_parameters()
                        .encodings
                        .first()
                        .and_then(|e| e.rtp_coding_parameters.ssrc)
                        .unwrap_or(0);
                    let header = rtc::rtp::header::Header {
                        version: 2,
                        payload_type: OPUS_PT,
                        sequence_number: seq,
                        timestamp: ts,
                        ssrc,
                        ..Default::default()
                    };
                    s.write_rtp(now, rtc::rtp::packet::Packet { header, payload })
                        .map_err(|e| e.to_string())
                }
                None => Err("no audio track".into()),
            },
            Cmd::Close { .. } => {
                let _ = c.pc.close();
                self.conns.remove(i);
                Ok(())
            }
            Cmd::Open { .. } | Cmd::Permit(_) => unreachable!(),
        };
        if let Err(e) = r {
            self.error(id, e);
        }
    }

    /// Send what the connection has to send, and pass its events and media to the page side.
    fn flush(&mut self, i: usize) {
        let c = &mut self.conns[i];
        while let Some(m) = c.pc.poll_write() {
            if let Some(s) = &c.socket {
                let _ = s.send_to(&m.message, m.transport.peer_addr);
            }
        }
        while let Some(e) = c.pc.poll_event() {
            let ev = match e {
                RTCPeerConnectionEvent::OnConnectionStateChangeEvent(state) => {
                    Event::State { id: c.id, state }
                }
                RTCPeerConnectionEvent::OnIceCandidateEvent(ice) => match ice.candidate.to_json() {
                    Ok(init) => Event::Candidate { id: c.id, init },
                    Err(_) => continue,
                },
                _ => continue,
            };
            let _ = self.events.send(ev);
        }
        while let Some(m) = c.pc.poll_read() {
            if let RTCMessage::RtpPacket(_, p) = m.message {
                let _ = self.events.send(Event::Rtp {
                    id: c.id,
                    len: p.payload.len(),
                });
            }
        }
    }

    /// Read every waiting datagram of one connection. A datagram from a refused address never reaches `rtc`, so `rtc-ice`
    /// cannot learn a peer-reflexive candidate from it.
    fn read(&mut self, i: usize, buf: &mut [u8]) {
        let filter = self.filter;
        let c = &mut self.conns[i];
        let Some(socket) = &c.socket else { return };
        let Ok(local_addr) = socket.local_addr() else {
            return;
        };
        // `WouldBlock` ends the batch; another error drops this wake's reads and the next `poll` tries again.
        while let Ok((n, peer_addr)) = socket.recv_from(buf) {
            if !filter.allows(peer_addr.ip()) {
                continue;
            }
            let t = TransportContext {
                local_addr,
                peer_addr,
                ecn: None,
                transport_protocol: TransportProtocol::UDP,
            };
            if let Err(e) = c.pc.handle_read(TaggedBytesMut {
                now: Instant::now(),
                transport: t,
                message: BytesMut::from(&buf[..n]),
            }) {
                let _ = self.events.send(Event::Error {
                    id: c.id,
                    error: e.to_string(),
                });
            }
        }
    }
}

/// A new peer connection that offers Opus, with a loopback host candidate when `loopback` is set.
fn open(loopback: bool) -> Result<(RTCPeerConnection, Option<UdpSocket>), String> {
    let s = |e: &dyn std::fmt::Display| e.to_string();
    let mut me = MediaEngine::default();
    me.register_codec(
        RTCRtpCodecParameters {
            rtp_codec: opus(),
            payload_type: OPUS_PT,
        },
        RtpCodecKind::Audio,
    )
    .map_err(|e| s(&e))?;
    let mut pc = RTCPeerConnectionBuilder::new()
        .with_configuration(RTCConfigurationBuilder::new().build())
        .with_media_engine(me)
        .build(Instant::now())
        .map_err(|e| s(&e))?;
    if !loopback {
        return Ok((pc, None));
    }
    let socket = UdpSocket::bind("127.0.0.1:0").map_err(|e| s(&e))?;
    socket.set_nonblocking(true).map_err(|e| s(&e))?;
    let addr = socket.local_addr().map_err(|e| s(&e))?;
    let base_config = CandidateConfig {
        network: "udp".to_owned(),
        address: addr.ip().to_string(),
        port: addr.port(),
        component: 1,
        ..Default::default()
    };
    let c = CandidateHostConfig {
        base_config,
        ..Default::default()
    }
    .new_candidate_host()
    .map_err(|e| s(&e))?;
    let init = RTCIceCandidate::from(&c).to_json().map_err(|e| s(&e))?;
    pc.add_local_candidate(init).map_err(|e| s(&e))?;
    Ok((pc, Some(socket)))
}
