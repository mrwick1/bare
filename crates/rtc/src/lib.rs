//! WebRTC calls (`docs/internal/design-webrtc.md`). One call thread per process owns every `rtc` peer connection and its
//! sockets. It sleeps in one blocking `poll()` on all sockets and a wake socket, with the timeout set to the next timer of any
//! connection. The page side sends [`Cmd`] messages and reads [`Event`] messages; it never sees a packet.
//!
//! - A request that the page awaits (`Cmd::Op`) carries a number. The call thread answers it with one `Event::Reply`.
//! - The page keeps its own edited local SDP. `rtc` gets its own string (`check_edit`).
//! - The address filter runs where packets and remote candidates reach `rtc` (`filter.rs`).
//! - Gathering: one host candidate on the default-route address, made when the connection opens with microphone permission. A
//!   test connection gets a loopback candidate instead. STUN and TURN come later.

pub mod audio;
pub mod camera;
pub mod filter;
pub mod opus;
pub mod ring;
pub mod wav;
#[cfg(test)]
mod reflexive_tests;
#[cfg(test)]
mod video_receive_tests;

use bytes::{Bytes, BytesMut};
use filter::Filter;
use rtc::data_channel::RTCDataChannelInit;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::media_engine::{MIME_TYPE_H264, MIME_TYPE_OPUS, MIME_TYPE_VP8, MediaEngine};
use rtc::peer_connection::configuration::{RTCConfigurationBuilder, RTCIceServer, RTCIceTransportPolicy};
use rtc::peer_connection::event::{RTCDataChannelEvent, RTCPeerConnectionEvent, RTCTrackEvent};
use rtc::peer_connection::message::RTCMessage;
use rtc::peer_connection::transport::{CandidateConfig, CandidateHostConfig, RTCIceCandidate, RTCSctpTransportState};
use rtc::peer_connection::{RTCPeerConnection, RTCPeerConnectionBuilder};
use rtc::rtp_transceiver::rtp_sender::{RTCPFeedback, RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind};
use rtc::rtp_transceiver::{RTCRtpSenderId, RTCRtpTransceiverDirection, RTCRtpTransceiverId, RTCRtpTransceiverInit};
use rtc::sansio::Protocol;
use rtc::shared::{TaggedBytesMut, TransportContext, TransportProtocol};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub use rtc::peer_connection::sdp::{RTCSdpType, RTCSessionDescription};
pub use rtc::peer_connection::state::RTCPeerConnectionState;
pub use rtc::peer_connection::transport::RTCIceCandidateInit;

/// A peer connection, named by the page side.
pub type Id = u32;

/// The Opus payload type that Bare offers.
const OPUS_PT: u8 = 111;

/// The settings of a new connection (`RTCConfiguration`).
#[derive(Clone, Debug, Default)]
pub struct Config {
    /// `(urls, username, credential)` of each ICE server.
    pub ice_servers: Vec<(Vec<String>, String, String)>,
    /// `iceTransportPolicy: "relay"`.
    pub relay_only: bool,
    /// One host candidate on 127.0.0.1 for local tests.
    pub loopback: bool,
}

/// A request that the page awaits. The call thread answers with `Event::Reply` and the same `req`.
#[derive(Debug)]
pub enum Op {
    CreateOffer { ice_restart: bool },
    CreateAnswer,
    /// `kind` is "offer", "answer", "pranswer" or "rollback". `sdp` is the page's text, maybe edited.
    SetLocal { kind: String, sdp: String },
    SetRemote { kind: String, sdp: String },
    AddCandidate(RTCIceCandidateInit),
    Stats,
}

/// What a request gives back.
#[derive(Debug)]
pub enum Answer {
    Done,
    /// The SDP that `rtc` made: `(type, sdp)`.
    Sdp(String, String),
    Stats(Vec<AudioStats>),
}

#[derive(Clone, Debug, Default)]
pub struct AudioStats {
    pub ssrc: u32,
    pub packets: u64,
    pub bytes: u64,
    pub samples: u64,
    pub energy: f64,
    pub level: f64,
}

/// A command from the page side to the call thread.
pub enum Cmd {
    Open { id: Id, config: Config },
    Op { id: Id, req: u32, op: Op },
    /// `addTransceiver(kind, {direction})` or the transceiver of `addTrack`. `kind` is "audio" or "video". An audio transceiver that
    /// sends gets a send encoding with `ssrc`, and its track gets `stream` and `track` as its `msid`. `remote` is true for the
    /// transceiver that the page makes for a section of a remote offer: the track then goes to the transceiver that the offer made.
    AddTransceiver { id: Id, kind: String, direction: String, ssrc: u32, stream: String, track: String, remote: bool },
    /// `transceiver.direction = direction`. `index` counts the transceivers that `AddTransceiver` added, from 0.
    SetDirection { id: Id, index: usize, direction: String },
    /// `createDataChannel`. `dc` is the page's number for the channel; the thread answers with `Event::Channel`.
    CreateChannel { id: Id, dc: u32, label: String, ordered: bool, max_retransmits: Option<u16>, max_packet_life_time: Option<u16>, protocol: String, negotiated: Option<u16> },
    ChannelSend { id: Id, dc: u32, data: Vec<u8>, text: bool },
    ChannelClose { id: Id, dc: u32 },
    /// The sender of transceiver `index` carries (or no longer carries) the live camera track.
    Camera { id: Id, index: usize, on: bool },
    /// The sender that carries the live microphone track.
    Microphone { id: Id, index: Option<usize> },
    /// Send one encoded audio frame on the first audio sender.
    SendRtp { id: Id, seq: u16, ts: u32, payload: Bytes },
    /// A permission change on the page.
    Permission { microphone: bool, camera: bool },
    Close { id: Id },
}

/// The newest decoded picture of each video: `(key, count, frame)`. The key of a remote video is `"<connection id>:<mid>"`. The
/// page side paints a picture when its count changed.
pub type Pictures = Arc<std::sync::Mutex<Vec<(String, u64, Arc<bare_media::Frame>)>>>;

/// Put a new picture under `key`.
fn publish(pictures: &Pictures, key: &str, f: bare_media::Frame) {
    let mut p = pictures.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match p.iter_mut().find(|e| e.0 == key) {
        Some(e) => {
            e.1 += 1;
            e.2 = Arc::new(f);
        }
        None => p.push((key.to_owned(), 1, Arc::new(f))),
    }
}

/// The receiving side of a remote video: RTP packets become access units, access units become pictures.
struct Remote {
    track: String,
    receiver: rtc::rtp_transceiver::RTCRtpReceiverId,
    key: String,
    depack: rtc::rtp::codec::h264::H264Packet,
    au: Vec<u8>,
    /// Made at the first packet: a call has many video receivers, and most get nothing.
    dec: Option<bare_media::VideoDecoder>,
    /// A picture came out of the decoder.
    shown: bool,
    /// When the last PLI went out.
    pli: Option<Instant>,
}

/// An event from the call thread to the page side.
#[derive(Debug)]
pub enum Event {
    Reply { id: Id, req: u32, result: Result<Answer, String> },
    /// A gathered local candidate. `None`: gathering is complete.
    Candidate { id: Id, candidate: Option<RTCIceCandidateInit> },
    /// `kind` is "connection", "ice", "gathering" or "signaling"; `state` is the state as the spec names it.
    State { id: Id, kind: &'static str, state: String },
    /// A remote track: its id, the `mid` of its transceiver and its stream ids.
    Track { id: Id, track: String, mid: String, streams: Vec<String> },
    /// The thread's number of a channel: `dc` is the page's number, `None` for a channel that the far side made.
    Channel { id: Id, dc: Option<u32>, chan: usize, label: String, protocol: String, ordered: bool },
    ChannelOpen { id: Id, chan: usize },
    ChannelMessage { id: Id, chan: usize, data: Vec<u8>, text: bool },
    ChannelClose { id: Id, chan: usize },
    Sctp { id: Id, state: RTCSctpTransportState, size: Option<u32>, channels: Option<u16> },
    /// An RTP packet arrived, with this payload size.
    Rtp { id: Id, len: usize },
    Error { id: Id, error: String },
}

/// The page side's handle to the call thread. Dropping it ends the thread.
pub struct Calls {
    tx: Option<Sender<Cmd>>,
    wake: UdpSocket,
    pub events: Receiver<Event>,
    pub pictures: Pictures,
    thread: Option<JoinHandle<()>>,
}

impl Calls {
    /// `notify` runs on the call thread after it sends events, so a page that sleeps can wake.
    pub fn new(filter: Filter, notify: fn()) -> std::io::Result<Calls> {
        Self::with_microphone(filter, None, notify)
    }

    pub fn with_microphone(filter: Filter, wav: Option<Arc<wav::Wav>>, notify: fn()) -> std::io::Result<Calls> {
        // A UDP socket connected to itself is the wake socket: it works the same on every OS that has `poll`.
        let rx_wake = UdpSocket::bind("127.0.0.1:0")?;
        rx_wake.connect(rx_wake.local_addr()?)?;
        rx_wake.set_nonblocking(true)?;
        let wake = rx_wake.try_clone()?;
        let (tx, rx) = mpsc::channel();
        let (etx, events) = mpsc::channel();
        let pictures = Pictures::default();
        let t = CallThread { rx, wake: rx_wake, events: etx, notify, filter, conns: Vec::new(), sent: false, capture: None, wav, microphone: false, camera_allowed: false, no_media: false, camera: None, no_camera: false, pictures: pictures.clone() };
        let thread = std::thread::Builder::new().name("bare-call".into()).spawn(move || t.run())?;
        Ok(Calls { tx: Some(tx), wake, events, pictures, thread: Some(thread) })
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
    /// The address of the host candidate. A datagram is read with the local address that `rtc` knows.
    local: Option<SocketAddr>,
    /// The page's number of each channel that the page made: `(page number, rtc id)`.
    channels: Vec<(u32, usize)>,
    sctp: Option<(RTCSctpTransportState, Option<u32>, Option<u16>)>,
    /// The last SDP that `create_offer` or `create_answer` gave, for `check_edit`.
    made: Option<RTCSessionDescription>,
    connected: bool,
    /// The RTP sequence number and timestamp of the next captured frame.
    seq: u16,
    ts: u32,
    /// One Opus decoder per remote SSRC.
    decoders: Vec<(AudioStats, opus::Decoder)>,
    mic: Option<usize>,
    /// The transceivers that `AddTransceiver` added, in order (`SetDirection`).
    added: Vec<usize>,
    /// The indexes in `added` whose sender carries the camera track (`Cmd::Camera`).
    cams: Vec<usize>,
    /// The RTP sequence number of the next video packet.
    vseq: u16,
    /// The camera made a key frame for this connection: its first frame must be one, and the camera may have run for another call.
    keyed: bool,
    /// The remote video tracks: their packets are not Opus.
    video: Vec<Remote>,
}

impl Conn {
    fn sctp_change(&mut self) -> Option<Event> {
        let t = self.pc.sctp()?;
        let current = (t.state(), t.max_message_size(), t.max_channels());
        if self.sctp == Some(current) {
            return None;
        }
        self.sctp = Some(current);
        let (state, size, channels) = current;
        Some(Event::Sctp { id: self.id, state, size, channels })
    }
}

/// The microphone and the speaker of the call thread: open while a connection with an audio sender is connected and the user allowed
/// the microphone.
struct Media {
    _audio: audio::Audio,
    _capture: audio::Stream,
    _playback: audio::Stream,
    mic: ring::Consumer,
    speaker: ring::Producer,
}

impl Media {
    fn open(wake: &UdpSocket) -> Result<Media, String> {
        let a = audio::Audio::open("Bare")?;
        let w = wake.try_clone().map_err(|e| e.to_string())?;
        let wake: audio::Wake = std::sync::Arc::new(move || {
            let _ = w.send(&[0]);
        });
        // About 340 ms each (a power of two): the call thread takes 20 ms frames as they come; a full ring drops samples.
        let (mic_tx, mic) = ring::Ring::new(16_384);
        let (speaker, play_rx) = ring::Ring::new(16_384);
        let capture = a.capture(None, mic_tx, wake.clone())?;
        let playback = a.playback(None, play_rx, wake)?;
        Ok(Media { _audio: a, _capture: capture, _playback: playback, mic, speaker })
    }
}

const AUDIO_FRAME_TIME: Duration = Duration::from_millis(20);

enum CaptureSource {
    Device(Media),
    File { position: u64, next: Instant },
}

struct Capture {
    source: CaptureSource,
    encoder: opus::Encoder,
}

/// Send one Opus frame with the payload type negotiated for this sender.
fn send_rtp(c: &mut Conn, now: Instant, seq: u16, ts: u32, payload: Bytes) -> Result<(), String> {
    let is_opus = |c: &RTCRtpCodecParameters| c.rtp_codec.mime_type.eq_ignore_ascii_case(MIME_TYPE_OPUS);
    let audio = if let Some(i) = c.mic {
        c.added.get(i).and_then(|&id| c.pc.rtp_transceiver(id)?.sender())
    } else {
        // The raw RTP command in core tests has no page track.
        let senders: Vec<RTCRtpSenderId> = c.pc.get_senders().collect();
        senders.into_iter().find(|&s| c.pc.rtp_sender(s).is_some_and(|mut s| s.get_parameters().encodings.first().is_some_and(|e| e.codec.mime_type.eq_ignore_ascii_case(MIME_TYPE_OPUS))))
    };
    let Some(mut s) = audio.and_then(|s| c.pc.rtp_sender(s)) else { return Err("no audio sender".into()) };
    let p = s.get_parameters();
    let ssrc = p.encodings.first().and_then(|e| e.rtp_coding_parameters.ssrc).unwrap_or(0);
    let payload_type = p.rtp_parameters.codecs.iter().find(|c| is_opus(c)).map_or(OPUS_PT, |c| c.payload_type);
    let header = rtc::rtp::header::Header { version: 2, payload_type, sequence_number: seq, timestamp: ts, ssrc, ..Default::default() };
    s.write_rtp(now, rtc::rtp::packet::Packet { header, payload }).map_err(|e| e.to_string())
}

/// Add one RTP packet of a remote video. The packet with the marker bit ends an access unit: it goes to the decoder, and each picture
/// that comes out is published. Gives `false` when the far side should send a key frame: the video starts, or a unit did not decode.
fn receive_video(v: &mut Remote, p: &rtc::rtp::packet::Packet, pictures: &Pictures) -> bool {
    use rtc::rtp::packetizer::Depacketizer;
    if let Ok(b) = v.depack.depacketize(&p.payload) {
        v.au.extend_from_slice(&b);
    }
    if !p.header.marker || v.au.is_empty() {
        return true;
    }
    let first = v.dec.is_none();
    if first {
        v.dec = bare_media::VideoDecoder::live(bare_media::Codec::H264).ok();
    }
    let au = std::mem::take(&mut v.au);
    let Some(d) = v.dec.as_mut() else { return true };
    if d.send(&au, i64::from(p.header.timestamp)).is_err() {
        return false;
    }
    while let Ok(Some(f)) = d.receive((0, 0)) {
        v.shown = true;
        publish(pictures, &v.key, f);
    }
    !first
}

/// Send one H.264 access unit on the sender of transceiver `index`, cut to packets of at most 1200 bytes, with the payload type that
/// the far side chose for H.264 in packetization mode 1.
fn send_video(c: &mut Conn, index: usize, now: Instant, ts: u32, au: &Bytes) -> Result<(), String> {
    use rtc::rtp::packetizer::Payloader;
    let sid = c.added.get(index).and_then(|&t| c.pc.rtp_transceiver(t)).and_then(|t| t.sender()).ok_or("no video sender")?;
    let Some(mut s) = c.pc.rtp_sender(sid) else { return Err("no video sender".into()) };
    let p = s.get_parameters();
    let ssrc = p.encodings.first().and_then(|e| e.rtp_coding_parameters.ssrc).unwrap_or(0);
    let h264 = |c: &&RTCRtpCodecParameters| c.rtp_codec.mime_type.eq_ignore_ascii_case(MIME_TYPE_H264);
    let payload_type = p.rtp_parameters.codecs.iter().filter(h264).find(|c| c.rtp_codec.sdp_fmtp_line.contains("packetization-mode=1")).map_or(H264_PT, |c| c.payload_type);
    let parts = rtc::rtp::codec::h264::H264Payloader::default().payload(1200, au).map_err(|e| e.to_string())?;
    let last = parts.len().saturating_sub(1);
    for (k, payload) in parts.into_iter().enumerate() {
        let header = rtc::rtp::header::Header { version: 2, marker: k == last, payload_type, sequence_number: c.vseq, timestamp: ts, ssrc, ..Default::default() };
        c.vseq = c.vseq.wrapping_add(1);
        s.write_rtp(now, rtc::rtp::packet::Packet { header, payload }).map_err(|e| e.to_string())?;
    }
    Ok(())
}

struct CallThread {
    rx: Receiver<Cmd>,
    wake: UdpSocket,
    events: Sender<Event>,
    notify: fn(),
    filter: Filter,
    conns: Vec<Conn>,
    /// An event went out since the last `notify`.
    sent: bool,
    capture: Option<Capture>,
    wav: Option<Arc<wav::Wav>>,
    microphone: bool,
    camera_allowed: bool,
    /// Opening the sound failed once: do not try again.
    no_media: bool,
    /// The camera: running while a connected call sends the camera track.
    camera: Option<camera::Camera>,
    /// Opening the camera failed once: do not try again.
    no_camera: bool,
    pictures: Pictures,
}

fn vp8() -> RTCRtpCodec {
    RTCRtpCodec { mime_type: MIME_TYPE_VP8.to_owned(), clock_rate: 90000, channels: 0, sdp_fmtp_line: String::new(), rtcp_feedback: vec![] }
}

/// The H.264 payload type that Bare offers. Teams sends and takes video in H.264 only.
const H264_PT: u8 = 102;

fn h264() -> RTCRtpCodec {
    let fb = ["nack", "nack pli", "ccm fir", "goog-remb"].map(|t| {
        let (typ, parameter) = t.split_once(' ').unwrap_or((t, ""));
        RTCPFeedback { typ: typ.to_owned(), parameter: parameter.to_owned() }
    });
    RTCRtpCodec {
        mime_type: MIME_TYPE_H264.to_owned(),
        clock_rate: 90000,
        channels: 0,
        sdp_fmtp_line: "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f".to_owned(),
        rtcp_feedback: fb.to_vec(),
    }
}

fn opus() -> RTCRtpCodec {
    RTCRtpCodec { mime_type: MIME_TYPE_OPUS.to_owned(), clock_rate: 48000, channels: 2, sdp_fmtp_line: "minptime=10;useinbandfec=1".to_owned(), rtcp_feedback: vec![] }
}

/// The address in a candidate line (`candidate:<foundation> <component> <transport> <priority> <address> <port> typ ...`).
/// `None` for a name (mDNS `.local`): Bare does not resolve those.
fn candidate_ip(line: &str) -> Option<IpAddr> {
    line.trim_start_matches("candidate:").split_whitespace().nth(4)?.parse().ok()
}

/// Remove the `a=candidate` lines of refused addresses from a remote SDP, so `set_remote_description` never adds them, and the
/// simulcast lines.
fn filter_sdp(sdp: &str, filter: Filter) -> String {
    let mut out = String::with_capacity(sdp.len());
    for line in sdp.split_inclusive('\n') {
        if let Some(c) = line.strip_prefix("a=")
            && c.starts_with("candidate:")
            && !candidate_ip(c.trim_end()).is_some_and(|ip| filter.allows(ip))
        {
            continue;
        }
        // Bare sends one layer. A section with `a=ssrc` lines and simulcast makes `rtc` wait for rid packets, and Teams sends the
        // plain SSRC: `rtc` drops the stream.
        if line.starts_with("a=rid:") || line.starts_with("a=simulcast:") {
            continue;
        }
        out.push_str(line);
    }
    out
}

/// The lines of an SDP that the page may not change: ICE credentials, the DTLS fingerprint and setup role, the media sections and
/// their `mid`.
fn fixed_lines(sdp: &str) -> Vec<&str> {
    sdp.lines().map(str::trim_end).filter(|l| ["a=ice-ufrag:", "a=ice-pwd:", "a=fingerprint:", "a=setup:", "a=mid:", "m="].iter().any(|p| l.starts_with(p))).map(|l| if l.starts_with("m=") { l.split(' ').next().unwrap_or(l) } else { l }).collect()
}

/// The SDP that `rtc` gets for the page's `setLocalDescription`: its own string when the page's text equals it or only edits what
/// the design allows (codecs, formats, bandwidth and attributes of a media section). Else `InvalidModificationError`.
fn check_edit(made: Option<&RTCSessionDescription>, kind: &str, sdp: &str) -> Result<RTCSessionDescription, String> {
    let Some(made) = made.filter(|m| m.sdp_type.to_string() == kind) else { return Err("InvalidStateError: no local description was made of this type".into()) };
    if sdp.is_empty() || sdp == made.sdp || fixed_lines(sdp) == fixed_lines(&made.sdp) {
        return Ok(made.clone());
    }
    Err("InvalidModificationError: the SDP changes ICE, DTLS or media sections".into())
}

/// The address of the interface that routes to the internet. No packet is sent: a UDP `connect` only picks the route.
fn default_route_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    Some(s.local_addr().ok()?.ip()).filter(|ip| !ip.is_unspecified())
}

fn description(kind: &str, sdp: String) -> RTCSessionDescription {
    let mut d = RTCSessionDescription::default();
    d.sdp_type = RTCSdpType::from(kind);
    d.sdp = sdp;
    d
}

impl CallThread {
    fn send(&mut self, e: Event) {
        self.sent = true;
        let _ = self.events.send(e);
    }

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
            self.media_step();
            self.video_step();
            for i in 0..self.conns.len() {
                self.flush(i);
            }
            if std::mem::take(&mut self.sent) {
                (self.notify)();
            }
            let now = Instant::now();
            let next = self.conns.iter_mut().filter_map(|c| c.pc.poll_timeout())
                .chain(self.capture.as_ref().and_then(|c| match c.source {
                    CaptureSource::File { next, .. } => Some(next),
                    CaptureSource::Device(_) => None,
                })).min();
            let timeout = next.map(|t| {
                let d = t.saturating_duration_since(now);
                Timespec { tv_sec: d.as_secs() as _, tv_nsec: d.subsec_nanos() as _ }
            });
            let ready: Vec<bool> = {
                let mut fds = vec![PollFd::new(&self.wake, PollFlags::IN)];
                let socks: Vec<&UdpSocket> = self.conns.iter().filter_map(|c| c.socket.as_ref()).collect();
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
                if self.conns[i].pc.poll_timeout().is_some_and(|t| t <= now)
                    && let Err(e) = self.conns[i].pc.handle_timeout(now)
                {
                    let id = self.conns[i].id;
                    self.send(Event::Error { id, error: e.to_string() });
                }
            }
        }
    }

    /// Send each captured 20 ms frame on the connected calls that carry the microphone.
    fn media_step(&mut self) {
        let want = self.microphone && self.conns.iter().any(|c| c.connected && c.mic.is_some());
        if !want {
            self.capture = None;
            return;
        }
        let now = Instant::now();
        if self.capture.is_none() && !self.no_media {
            let open = || {
                let encoder = opus::Encoder::new()?;
                let source = if self.wav.is_some() {
                    CaptureSource::File { position: 0, next: now }
                } else {
                    CaptureSource::Device(Media::open(&self.wake)?)
                };
                Ok::<_, String>(Capture { source, encoder })
            };
            match open() {
                Ok(c) => self.capture = Some(c),
                Err(e) => {
                    self.no_media = true;
                    let id = self.conns[0].id;
                    self.send(Event::Error { id, error: format!("audio: {e}") });
                }
            }
        }
        let Some(capture) = &mut self.capture else { return };
        let (mut pcm, mut pkt) = ([0i16; opus::FRAME], [0u8; 1500]);
        loop {
            match &mut capture.source {
                CaptureSource::Device(m) if m.mic.len() >= opus::FRAME => { m.mic.pop(&mut pcm); }
                CaptureSource::File { position, next } if now >= *next => {
                    self.wav.as_ref().expect("file source").fill(position, &mut pcm);
                    *next += AUDIO_FRAME_TIME;
                    if *next <= now { *next = now + AUDIO_FRAME_TIME; }
                }
                _ => break,
            }
            let n = capture.encoder.encode(&pcm, &mut pkt).unwrap_or(0);
            for c in self.conns.iter_mut().filter(|c| c.connected && c.mic.is_some()) {
                // A failed encode or a DTX frame advances the RTP clock with no packet.
                if n > 2 && send_rtp(c, now, c.seq, c.ts, Bytes::copy_from_slice(&pkt[..n])).is_ok() {
                    c.seq = c.seq.wrapping_add(1);
                }
                c.ts = c.ts.wrapping_add(opus::FRAME as u32);
            }
        }
    }

    /// Open or close the camera as the calls need it, and send each encoded frame on every sender of the camera track.
    fn video_step(&mut self) {
        let want = self.camera_allowed && self.conns.iter().any(|c| c.connected && !c.cams.is_empty());
        if !want {
            self.camera = None;
            return;
        }
        if self.camera.is_none() && !self.no_camera {
            let w = self.wake.try_clone();
            match w.map_err(|e| e.to_string()).and_then(|w| camera::Camera::start(Arc::new(move || drop(w.send(&[0]))), self.pictures.clone())) {
                Ok(cam) => self.camera = Some(cam),
                Err(e) => {
                    self.no_camera = true;
                    let id = self.conns[0].id;
                    self.send(Event::Error { id, error: format!("camera: {e}") });
                }
            }
        }
        let Some(cam) = &self.camera else { return };
        for c in self.conns.iter_mut().filter(|c| c.connected && !c.cams.is_empty() && !c.keyed) {
            c.keyed = true;
            cam.key.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let now = Instant::now();
        while let Ok(f) = cam.frames.try_recv() {
            let ts = (f.at.saturating_duration_since(cam.start).as_micros() * 9 / 100) as u32;
            let au = Bytes::from(f.data);
            for c in self.conns.iter_mut().filter(|c| c.connected) {
                for k in c.cams.clone() {
                    let _ = send_video(c, k, now, ts, &au);
                }
            }
        }
    }

    fn command(&mut self, cmd: Cmd) {
        let now = Instant::now();
        let filter = self.filter;
        let id = match &cmd {
            Cmd::Permission { microphone, camera } => {
                self.microphone = *microphone && !filter.allow_all;
                self.camera_allowed = *camera && !filter.allow_all;
                self.filter.permitted = if filter.loopback { *microphone } else { *microphone || *camera };
                return;
            }
            Cmd::Open { id, config } => {
                match open(config, filter) {
                    Ok((pc, socket, local)) => self.conns.push(Conn { id: *id, pc, socket, local, channels: Vec::new(), sctp: None, made: None, connected: false, seq: 0, ts: 0, decoders: Vec::new(), mic: None, added: Vec::new(), cams: Vec::new(), vseq: 0, keyed: false, video: Vec::new() }),
                    Err(e) => self.send(Event::Error { id: *id, error: e }),
                }
                return;
            }
            Cmd::Op { id, .. } | Cmd::AddTransceiver { id, .. } | Cmd::SetDirection { id, .. } | Cmd::Camera { id, .. } | Cmd::Microphone { id, .. } | Cmd::CreateChannel { id, .. } | Cmd::ChannelSend { id, .. } | Cmd::ChannelClose { id, .. } | Cmd::SendRtp { id, .. } | Cmd::Close { id } => *id,
        };
        let Some(i) = self.conns.iter().position(|c| c.id == id) else {
            if let Cmd::Op { req, .. } = cmd {
                self.send(Event::Reply { id, req, result: Err("InvalidStateError: the connection is closed".into()) });
            }
            return;
        };
        let c = &mut self.conns[i];
        let mut out = Vec::new();
        let r: Result<(), String> = match cmd {
            Cmd::Op { req, op, .. } => {
                let result = match op {
                    Op::CreateOffer { ice_restart } => {
                        if ice_restart {
                            c.pc.restart_ice();
                        }
                        c.pc.create_offer(None).map(|d| {
                            let a = Answer::Sdp(d.sdp_type.to_string(), d.sdp.clone());
                            c.made = Some(d);
                            a
                        })
                    }
                    .map_err(|e| e.to_string()),
                    Op::CreateAnswer => c
                        .pc
                        .create_answer(None)
                        .map(|d| {
                            let a = Answer::Sdp(d.sdp_type.to_string(), d.sdp.clone());
                            c.made = Some(d);
                            a
                        })
                        .map_err(|e| e.to_string()),
                    Op::SetLocal { kind, sdp } => {
                        let d = if kind == "rollback" { Ok(description("rollback", String::new())) } else { check_edit(c.made.as_ref(), &kind, &sdp) };
                        d.and_then(|d| c.pc.set_local_description(now, d).map(|_| Answer::Done).map_err(|e| e.to_string()))
                    }
                    Op::SetRemote { kind, sdp } => c.pc.set_remote_description(now, description(&kind, filter_sdp(&sdp, filter))).map(|_| Answer::Done).map_err(|e| e.to_string()),
                    Op::AddCandidate(init) => match candidate_ip(&init.candidate) {
                        Some(ip) if filter.allows(ip) => c.pc.add_remote_candidate(init).map(|_| Answer::Done).map_err(|e| e.to_string()),
                        // An empty candidate ends the remote candidates. A refused one is dropped with no error, as a browser drops an
                        // unreachable one.
                        _ => Ok(Answer::Done),
                    },
                    Op::Stats => Ok(Answer::Stats(c.decoders.iter().map(|(stats, _)| stats.clone()).collect())),
                };
                out.extend(c.sctp_change());
                out.push(Event::Reply { id, req, result });
                Ok(())
            }
            Cmd::AddTransceiver { kind, direction, ssrc, stream, track, remote, .. } => {
                // Every transceiver gets a track, so that a later `SetDirection` can make it send. A video track sends nothing: Bare has
                // no camera. `rtc` adds a transceiver with a track only with a direction that sends; the page's direction is set after.
                let direction = RTCRtpTransceiverDirection::from(direction.as_str());
                let (k, codec) = if kind == "audio" { (RtpCodecKind::Audio, opus()) } else { (RtpCodecKind::Video, h264()) };
                let enc = RTCRtpEncodingParameters { rtp_coding_parameters: RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() }, codec, ..Default::default() };
                let track = MediaStreamTrack::new(stream, track, kind.clone(), k, vec![enc]);
                let init = RTCRtpTransceiverInit { direction: RTCRtpTransceiverDirection::Sendrecv, streams: vec![], send_encodings: vec![] };
                // `add_track` takes the first transceiver of the kind with no sender: the one that the offer made for the section.
                let added = if remote { c.pc.add_track(track).map(RTCRtpTransceiverId::from) } else { c.pc.add_transceiver_from_track(track, Some(init)) };
                added.map(|t| {
                    c.added.push(t);
                    if let Some(mut x) = c.pc.rtp_transceiver(t) {
                        x.set_direction(direction);
                    }
                })
                .map_err(|e| e.to_string())
            }
            Cmd::SetDirection { index, direction, .. } => {
                if let Some(mut x) = c.added.get(index).and_then(|&t| c.pc.rtp_transceiver(t)) {
                    x.set_direction(RTCRtpTransceiverDirection::from(direction.as_str()));
                }
                Ok(())
            }
            Cmd::Microphone { index, .. } => {
                c.mic = index;
                Ok(())
            }
            Cmd::Camera { index, on, .. } => {
                c.cams.retain(|&k| k != index);
                if on {
                    c.cams.push(index);
                }
                Ok(())
            }
            Cmd::CreateChannel { dc, label, ordered, max_retransmits, max_packet_life_time, protocol, negotiated, .. } => {
                let init = RTCDataChannelInit { ordered, max_retransmits, max_packet_life_time, protocol: protocol.clone(), negotiated };
                match c.pc.create_data_channel(&label, Some(init)) {
                    Ok(ch) => {
                        let chan = ch.id();
                        c.channels.push((dc, chan));
                        out.push(Event::Channel { id, dc: Some(dc), chan, label, protocol, ordered });
                        Ok(())
                    }
                    Err(e) => Err(e.to_string()),
                }
            }
            Cmd::ChannelSend { dc, data, text, .. } => match c.pc.data_channel(dc as usize) {
                Some(mut ch) if text => ch.send_text(now, String::from_utf8_lossy(&data).into_owned()).map_err(|e| e.to_string()),
                Some(mut ch) => ch.send(now, BytesMut::from(&data[..])).map_err(|e| e.to_string()),
                None => Err("no such channel".into()),
            },
            Cmd::ChannelClose { dc, .. } => match c.pc.data_channel(dc as usize) {
                Some(mut ch) => ch.close().map_err(|e| e.to_string()),
                None => Ok(()),
            },
            Cmd::SendRtp { seq, ts, payload, .. } => send_rtp(c, now, seq, ts, payload),
            Cmd::Close { .. } => {
                let _ = c.pc.close();
                self.conns.remove(i);
                Ok(())
            }
            Cmd::Open { .. } | Cmd::Permission { .. } => unreachable!(),
        };
        if let Err(error) = r {
            out.push(Event::Error { id, error });
        }
        for e in out {
            self.send(e);
        }
    }

    /// Send what the connection has to send, and pass its events and media to the page side.
    fn flush(&mut self, i: usize) {
        let mut out = Vec::new();
        let mut speaker = self.capture.as_mut().and_then(|c| match &mut c.source {
            CaptureSource::Device(m) => Some(&mut m.speaker),
            CaptureSource::File { .. } => None,
        });
        let key = self.camera.as_ref().map(|c| &c.key);
        let pictures = &self.pictures;
        let c = &mut self.conns[i];
        let id = c.id;
        while let Some(m) = c.pc.poll_write() {
            if let Some(s) = &c.socket && self.filter.allows(m.transport.peer_addr.ip()) {
                let _ = s.send_to(&m.message, m.transport.peer_addr);
            }
        }
        out.extend(c.sctp_change());
        while let Some(e) = c.pc.poll_event() {
            let ev = match e {
                RTCPeerConnectionEvent::OnConnectionStateChangeEvent(s) => {
                    c.connected = s == RTCPeerConnectionState::Connected;
                    Event::State { id, kind: "connection", state: s.to_string() }
                }
                RTCPeerConnectionEvent::OnIceConnectionStateChangeEvent(s) => Event::State { id, kind: "ice", state: s.to_string() },
                RTCPeerConnectionEvent::OnIceGatheringStateChangeEvent(s) => Event::State { id, kind: "gathering", state: s.to_string() },
                RTCPeerConnectionEvent::OnSignalingStateChangeEvent(s) => Event::State { id, kind: "signaling", state: s.to_string() },
                RTCPeerConnectionEvent::OnIceCandidateEvent(ice) => match ice.candidate.to_json() {
                    Ok(init) => Event::Candidate { id, candidate: Some(init) },
                    Err(_) => continue,
                },
                RTCPeerConnectionEvent::OnTrack(RTCTrackEvent::OnOpen(init)) => {
                    let ids: Vec<_> = c.pc.get_transceivers().collect();
                    let mid = ids.into_iter().find_map(|t| c.pc.rtp_transceiver(t).filter(|t| t.receiver() == Some(init.receiver_id)).and_then(|t| t.mid().clone())).unwrap_or_default();
                    if c.pc.rtp_receiver(init.receiver_id).is_some_and(|r| r.track().kind() == RtpCodecKind::Video) {
                        let depack = rtc::rtp::codec::h264::H264Packet::default();
                        c.video.push(Remote { track: init.track_id.to_string(), receiver: init.receiver_id, key: format!("{id}:{mid}"), depack, au: Vec::new(), dec: None, shown: false, pli: None });
                    }
                    Event::Track { id, track: init.track_id.to_string(), mid, streams: init.stream_ids.iter().map(ToString::to_string).collect() }
                }
                RTCPeerConnectionEvent::OnDataChannel(RTCDataChannelEvent::OnOpen(chan)) => {
                    if !c.channels.iter().any(|&(_, k)| k == chan)
                        && let Some(ch) = c.pc.data_channel(chan)
                    {
                        out.push(Event::Channel { id, dc: None, chan, label: ch.label().to_owned(), protocol: ch.protocol().to_owned(), ordered: ch.ordered() });
                    }
                    Event::ChannelOpen { id, chan }
                }
                RTCPeerConnectionEvent::OnDataChannel(RTCDataChannelEvent::OnClose(chan)) => Event::ChannelClose { id, chan },
                _ => continue,
            };
            out.push(ev);
        }
        while let Some(m) = c.pc.poll_read() {
            // A video stream can start with no `OnTrack` event (Teams to the organizer): it is still a video, not Opus.
            if let RTCMessage::RtpPacket(t, _) = &m.message
                && !c.video.iter().any(|v| v.track == *t)
            {
                let ids: Vec<_> = c.pc.get_transceivers().collect();
                let found = ids.into_iter().find_map(|x| {
                    let x = c.pc.rtp_transceiver(x)?;
                    let (r, mid) = (x.receiver()?, x.mid().clone().unwrap_or_default());
                    let rk = c.pc.rtp_receiver(r)?;
                    (rk.track().track_id() == t && rk.track().kind() == RtpCodecKind::Video).then_some((r, mid))
                });
                if let Some((receiver, mid)) = found {
                    let depack = rtc::rtp::codec::h264::H264Packet::default();
                    c.video.push(Remote { track: t.to_string(), receiver, key: format!("{id}:{mid}"), depack, au: Vec::new(), dec: None, shown: false, pli: None });
                }
            }
            match m.message {
                RTCMessage::RtpPacket(t, p) if c.video.iter().any(|v| v.track == t) => {
                    let v = c.video.iter_mut().find(|v| v.track == t).expect("checked");
                    // Until the first picture, ask again each second: a media server can drop a PLI, and a sender makes a key frame
                    // only when it is asked.
                    let now = Instant::now();
                    let again = !v.shown && v.pli.is_none_or(|at| now.duration_since(at) >= std::time::Duration::from_secs(1));
                    if (!receive_video(v, &p, pictures) || again)
                        && let Some(mut r) = c.pc.rtp_receiver(v.receiver)
                    {
                        v.pli = Some(now);
                        let pli = rtc::rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication { sender_ssrc: 0, media_ssrc: p.header.ssrc };
                        let _ = r.write_rtcp(now, vec![Box::new(pli)]);
                    }
                }
                // A PLI or a FIR on a sender of ours: the far side lost the picture and needs a key frame.
                RTCMessage::RtcpPacket(_, ps) => {
                    use rtc::rtcp::header::{FORMAT_FIR, FORMAT_PLI, PacketType};
                    if ps.iter().any(|p| p.header().packet_type == PacketType::PayloadSpecificFeedback && [FORMAT_PLI, FORMAT_FIR].contains(&p.header().count))
                        && let Some(k) = key
                    {
                        k.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                RTCMessage::RtpPacket(_, p) => {
                    let ssrc = p.header.ssrc;
                    if self.filter.allow_all {
                        out.push(Event::Rtp { id, len: p.payload.len() });
                    }
                    let i = match c.decoders.iter().position(|(s, _)| s.ssrc == ssrc) {
                        Some(i) => i,
                        None => match opus::Decoder::new() {
                            Ok(d) => {
                                c.decoders.push((AudioStats { ssrc, ..AudioStats::default() }, d));
                                c.decoders.len() - 1
                            }
                            Err(_) => continue,
                        },
                    };
                    let (s, decoder) = &mut c.decoders[i];
                    // Opus packets can carry up to 120 ms.
                    let mut pcm = [0i16; opus::FRAME * 6];
                    if let Ok(n) = decoder.decode(Some(&p.payload), &mut pcm) {
                        let pcm = &pcm[..n];
                        let energy = pcm.iter().map(|&sample| {
                            let sample = f64::from(sample) / 32768.0;
                            sample * sample
                        }).sum::<f64>();
                        s.packets += 1;
                        s.bytes += p.payload.len() as u64;
                        s.samples += n as u64;
                        s.energy += energy / 48000.0;
                        s.level = (energy / n.max(1) as f64).sqrt();
                        if let Some(sp) = &mut speaker && sp.free() >= n {
                            sp.push(pcm);
                        }
                    }
                }
                RTCMessage::DataChannelMessage(chan, msg) => out.push(Event::ChannelMessage { id, chan, data: msg.data.to_vec(), text: msg.is_string }),
                _ => {}
            }
        }
        for e in out {
            self.send(e);
        }
    }

    /// Read every waiting datagram of one connection. A datagram from a refused address never reaches `rtc`, so `rtc-ice` cannot learn
    /// a peer-reflexive candidate from it.
    fn read(&mut self, i: usize, buf: &mut [u8]) {
        let filter = self.filter;
        let c = &mut self.conns[i];
        let (Some(socket), Some(local_addr)) = (&c.socket, c.local) else { return };
        // `WouldBlock` ends the batch; another error drops this wake's reads and the next `poll` tries again.
        while let Ok((n, peer_addr)) = socket.recv_from(buf) {
            if !filter.allows(peer_addr.ip()) {
                continue;
            }
            let t = TransportContext { local_addr, peer_addr, ecn: None, transport_protocol: TransportProtocol::UDP };
            if let Err(e) = c.pc.handle_read(TaggedBytesMut { now: Instant::now(), transport: t, message: BytesMut::from(&buf[..n]) }) {
                self.sent = true;
                let _ = self.events.send(Event::Error { id: c.id, error: e.to_string() });
            }
        }
    }
}

/// A new peer connection that offers Opus. It gets a host candidate on the default-route address when the user allowed the
/// microphone, or a loopback candidate for tests.
/// The public address of `socket`: the answer of the first UDP STUN or TURN server of `servers` to a binding request. `None` when
/// no server answers in about 1 s.
fn reflexive(socket: &UdpSocket, servers: &[(Vec<String>, String, String)]) -> Option<SocketAddr> {
    use rtc::stun::message::{BINDING_REQUEST, BINDING_SUCCESS, Getter, Message, TransactionId};
    use std::net::ToSocketAddrs;
    let host = servers.iter().flat_map(|s| &s.0).find_map(|u| {
        let rest = u.strip_prefix("stun:").or_else(|| u.strip_prefix("turn:"))?;
        let (hostport, query) = rest.split_once('?').unwrap_or((rest, ""));
        (!query.contains("transport=tcp")).then_some(hostport)
    })?;
    let to = if host.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) { host.to_owned() } else { format!("{host}:3478") };
    let to = to.to_socket_addrs().ok()?.find(SocketAddr::is_ipv4)?;
    let mut req = Message::new();
    req.build(&[Box::new(BINDING_REQUEST), Box::new(TransactionId::new())]).ok()?;
    socket.set_nonblocking(false).ok()?;
    socket.set_read_timeout(Some(std::time::Duration::from_millis(500))).ok()?;
    let mut found = None;
    let mut buf = [0u8; 1500];
    'tries: for _ in 0..2 {
        if socket.send_to(&req.raw, to).is_err() {
            break;
        }
        while let Ok((n, from)) = socket.recv_from(&mut buf) {
            let mut res = Message::new();
            if from == to && res.unmarshal_binary(&buf[..n]).is_ok() && res.typ == BINDING_SUCCESS && res.transaction_id == req.transaction_id {
                let mut a = rtc::stun::xoraddr::XorMappedAddress::default();
                if a.get_from(&res).is_ok() {
                    found = Some(SocketAddr::new(a.ip, a.port));
                }
                break 'tries;
            }
        }
    }
    let _ = socket.set_read_timeout(None);
    let _ = socket.set_nonblocking(true);
    found
}

fn open(config: &Config, filter: Filter) -> Result<(RTCPeerConnection, Option<UdpSocket>, Option<SocketAddr>), String> {
    let s = |e: &dyn std::fmt::Display| e.to_string();
    let mut me = MediaEngine::default();
    me.register_codec(RTCRtpCodecParameters { rtp_codec: opus(), payload_type: OPUS_PT }, RtpCodecKind::Audio).map_err(|e| s(&e))?;
    me.register_codec(RTCRtpCodecParameters { rtp_codec: h264(), payload_type: H264_PT }, RtpCodecKind::Video).map_err(|e| s(&e))?;
    me.register_codec(RTCRtpCodecParameters { rtp_codec: vp8(), payload_type: 96 }, RtpCodecKind::Video).map_err(|e| s(&e))?;
    let servers = config.ice_servers.iter().map(|(urls, username, credential)| RTCIceServer { urls: urls.clone(), username: username.clone(), credential: credential.clone() }).collect();
    let policy = if config.relay_only { RTCIceTransportPolicy::Relay } else { RTCIceTransportPolicy::All };
    let configuration = RTCConfigurationBuilder::new().with_ice_servers(servers).with_ice_transport_policy(policy).build();
    let mut pc = RTCPeerConnectionBuilder::new().with_configuration(configuration).with_media_engine(me).build(Instant::now()).map_err(|e| s(&e))?;
    let ip = if config.loopback && !config.relay_only {
        IpAddr::from([127, 0, 0, 1])
    } else if filter.permitted && !config.relay_only {
        match default_route_ip() {
            Some(ip) => ip,
            None => {
                pc.add_local_candidate(RTCIceCandidateInit::default()).map_err(|e| s(&e))?;
                return Ok((pc, None, None));
            }
        }
    } else {
        // No address to give: gathering ends at once.
        pc.add_local_candidate(RTCIceCandidateInit::default()).map_err(|e| s(&e))?;
        return Ok((pc, None, None));
    };
    let socket = UdpSocket::bind(SocketAddr::new(ip, 0)).map_err(|e| s(&e))?;
    socket.set_nonblocking(true).map_err(|e| s(&e))?;
    let addr = socket.local_addr().map_err(|e| s(&e))?;
    let base_config = CandidateConfig { network: "udp".to_owned(), address: addr.ip().to_string(), port: addr.port(), component: 1, ..Default::default() };
    let c = CandidateHostConfig { base_config, ..Default::default() }.new_candidate_host().map_err(|e| s(&e))?;
    let init = RTCIceCandidate::from(&c).to_json().map_err(|e| s(&e))?;
    pc.add_local_candidate(init).map_err(|e| s(&e))?;
    // Behind a NAT, the peer can reach the host candidate only through its public address (a TURN relay of the peer lets in
    // only the addresses that it knows).
    if !config.loopback && let Some(public) = reflexive(&socket, &config.ice_servers).filter(|p| *p != addr) {
        let line = format!("candidate:2 1 udp 1694498815 {} {} typ srflx raddr {} rport {}", public.ip(), public.port(), addr.ip(), addr.port());
        pc.add_local_candidate(RTCIceCandidateInit { candidate: line, ..Default::default() }).map_err(|e| s(&e))?;
    }
    // No relay candidate: gathering ends now.
    pc.add_local_candidate(RTCIceCandidateInit::default()).map_err(|e| s(&e))?;
    Ok((pc, Some(socket), Some(addr)))
}
