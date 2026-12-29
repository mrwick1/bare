//! The native side of WebRTC (`shims/webrtc.js`, `docs/internal/design-webrtc.md`). Disable it with `BARE_WEBRTC=0`.
//! The shim calls one native, `rtc(op, ...)`. The call thread of `bare-rtc` owns the connections; this file only moves commands and
//! events between it and the page.
//!
//! - `rtc(0, config, cb)` opens a connection and gives its id. `config` is lines: `relay` or `all`, then one line per ICE server,
//!   `urls<TAB>username<TAB>credential` with the URLs joined by spaces. `cb(kind, ...)` gets the events of the connection.
//! - `rtc(1, id, req, op, a, b, c)`: a request that the page awaits. `op` 0 createOffer (`a`: ICE restart), 1 createAnswer,
//!   2 setLocalDescription (`a` type, `b` sdp), 3 setRemoteDescription, 4 addIceCandidate (`a` candidate, `b` sdpMid, `c`
//!   sdpMLineIndex), 5 getStats. The reply comes as event 0.
//! - `rtc(2, id, kind, direction, ssrc, stream id, track id)` adds a transceiver. `rtc(3, id, dc, label, ordered, maxRetransmits, maxPacketLifeTime,
//!   protocol, negotiatedId)` makes a data channel (`-1`: none). `rtc(4, id, chan, data)` sends a string or bytes on a channel,
//!   `rtc(5, id, chan)` closes it, `rtc(6, id)` closes the connection.
//! - `rtc(7)` asks for the microphone: gives 0 granted, 1 denied.
//! - `rtc(8, id, index, direction)` sets the direction of a transceiver. `rtc(9, id, index, on)`: its sender carries the live camera
//!   track (1) or not (0).
//! - `rtc(13, id, index)` selects the sender of the live microphone track (-1: none).
//! - `rtc(11, element, key)`: the `<video>` shows the picture with this key (`bare_rtc::Pictures`), or none for "".
//! - `rtc(12, key)` gives the size of the newest picture with this key as "width height", or "".
//! - `rtc(10)` asks for the camera: gives its name, or 1 denied, or 3 for no camera.
//! - Events, each in its own task with a microtask checkpoint: 0 reply (req, error or null, type, sdp), 1 candidate (candidate,
//!   sdpMid, sdpMLineIndex; null when gathering ends), 2 state (kind, state), 3 track (track id, mid, stream ids joined by spaces),
//!   4 channel (page number or -1, channel id, label, protocol, ordered), 5 channel open (id), 6 channel message (id, data), 7
//!   channel close (id), 8 error (text), 9 SCTP transport change (state, max message size, max channels).
//!
//! The call thread starts at the first connection of the page and ends with the page.
//!
//! A real camera or microphone needs a stored grant. The driver can select a WAV for one origin in a session.

use crate::browser::{Dom, R};
use crate::browser_scoped::*;
use crate::eng::{Eng, Ops};
use bare_js_api::{Args, Engine, Local, Persistent, Type};
use bare_rtc::filter::Filter;
use bare_rtc::{Answer, Calls, Cmd, Config, Event, Op, RTCIceCandidateInit};
use std::sync::atomic::{AtomicBool, Ordering};

/// The shims stay lazy. A process can disable them with `BARE_WEBRTC=0`.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("BARE_WEBRTC").is_ok_and(|v| v == "0")) || TEST.load(Ordering::Relaxed)
}

/// Tests: WebRTC is on, and connections use loopback candidates that the filter passes.
pub(crate) static TEST: AtomicBool = AtomicBool::new(false);

/// The WebRTC state of a page.
#[derive(Default)]
pub(crate) struct Page {
    calls: Option<Calls>,
    /// The callback of each open connection.
    cbs: Vec<(u32, Persistent)>,
    next: u32,
    got: Vec<Event>,
    /// The object of `navigator.mediaDevices`, once the shim ran.
    pub(crate) md: Option<Persistent>,
    /// The current microphone and camera grants of the call thread.
    grants: (bool, bool),
    /// Each `<video>` that shows a call video: the key of its picture (`bare_rtc::Pictures`) and the count of the picture it shows.
    pub(crate) shown: Vec<(bare_html::dom::NodeId, String, u64)>,
}

impl Page {
    /// Give each `<video>` of a call its newest picture. Gives whether a picture changed and whether a call video shows.
    pub(crate) fn frames(&mut self, doc: &mut bare_html::dom::Document) -> (bool, bool) {
        let Some(c) = &self.calls else { return (false, false) };
        let pictures = c.pictures.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut changed = false;
        for (n, key, shown) in &mut self.shown {
            let Some((_, count, f)) = pictures.iter().find(|p| p.0 == *key) else { continue };
            if count != shown {
                *shown = *count;
                let px: std::sync::Arc<[u32]> = f.bgra.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
                doc.set_image(*n, Some((f.width, f.height, px.into())));
                changed = true;
            }
        }
        (changed, !self.shown.is_empty())
    }
}

impl Page {
    /// Take what the call thread sent. Gives whether an event waits for the page.
    pub(crate) fn pull(&mut self) -> bool {
        if let Some(c) = &self.calls {
            self.got.extend(c.events.try_iter());
        }
        !self.got.is_empty()
    }

    pub(crate) fn open(&self) -> bool {
        !self.cbs.is_empty()
    }
}

/// `rtc(op, ...)` of `shims/webrtc.js`.
pub(crate) fn host<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let num = |s: &mut Sc<'s, E>, i: usize| {
        let v = arg_s::<E>(s, a, i);
        if matches!(s.type_of(v), Type::Number) { s.to_number(v).unwrap_or(-1.0) } else { -1.0 }
    };
    let opt = |s: &mut Sc<'s, E>, i: usize| {
        let n = num(s, i);
        (n >= 0.0).then_some(n as u16)
    };
    let op = num(s, 0) as u8;
    if op == 7 {
        return Ok(s.number(if granted(d, "microphone") { 0.0 } else { 1.0 }));
    }
    if op == 12 {
        let key = d.arg_str_s(s, a, 1)?;
        let page = d.fetch.webrtc.borrow();
        let size = page.calls.as_ref().and_then(|c| {
            let p = c.pictures.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            p.iter().find(|e| e.0 == key).map(|e| (e.2.width, e.2.height))
        });
        return Ok(s.string(&size.map_or(String::new(), |(w, h)| format!("{w} {h}")))?);
    }
    if op == 11 {
        let v = arg_s::<E>(s, a, 1);
        let n = d.el_s(s, v)?;
        let key = d.arg_str_s(s, a, 2)?;
        let mut page = d.fetch.webrtc.borrow_mut();
        page.shown.retain(|e| e.0 != n);
        if !key.is_empty() {
            page.shown.push((n, key, 0));
        }
        return Ok(s.undefined());
    }
    if op == 10 {
        return match camera(d) {
            Ok(name) => s.string(&name),
            Err(n) => Ok(s.number(n)),
        };
    }
    let grants = (op == 0).then(|| (granted(d, "microphone"), granted(d, "camera")));
    let mut page = d.fetch.webrtc.borrow_mut();
    if let Some((microphone, camera)) = grants {
        let text = d.arg_str_s(s, a, 1)?;
        let raw = raw_arg::<E>(s, a, 2).ok_or_else(|| s.type_error("no callback"))?;
        let cb = old::<E, _>(s, |it| Ok(it.persist_value(raw)))?;
        let mut lines = text.lines();
        let test = TEST.load(Ordering::Relaxed);
        let emulation = d.emu.borrow();
        let fake = emulation.as_ref().and_then(|e| e.microphone.as_ref()).filter(|f| f.origin == crate::browser_basics::doc_origin(d));
        let loopback = fake.is_some_and(|f| f.loopback);
        let mut config = Config { relay_only: lines.next() == Some("relay"), loopback: test || loopback && microphone, ..Config::default() };
        for l in lines {
            let mut f = l.split('\t');
            let urls = f.next().unwrap_or("").split(' ').filter(|u| !u.is_empty()).map(str::to_owned).collect();
            config.ice_servers.push((urls, f.next().unwrap_or("").to_owned(), f.next().unwrap_or("").to_owned()));
        }
        if page.calls.is_none() {
            let filter = Filter { permitted: microphone || camera, allow_all: test, loopback };
            let wav = fake.map(|f| f.wav.clone());
            page.calls = Some(Calls::with_microphone(filter, wav, bare_net::parallel::wake).map_err(|e| s.type_error(&e.to_string()))?);
        }
        if page.grants != (microphone, camera) {
            page.grants = (microphone, camera);
            page.calls.as_ref().expect("made above").send(Cmd::Permission { microphone, camera });
        }
        let id = page.next;
        page.next += 1;
        page.cbs.push((id, cb));
        page.calls.as_ref().expect("made above").send(Cmd::Open { id, config });
        return Ok(s.number(f64::from(id)));
    }
    let id = num(s, 1) as u32;
    let cmd = match op {
        1 => {
            let req = num(s, 2) as u32;
            let a3 = d.arg_str_s(s, a, 4)?;
            let op = match num(s, 3) as u8 {
                0 => Op::CreateOffer { ice_restart: a3 == "true" },
                1 => Op::CreateAnswer,
                2 => Op::SetLocal { kind: a3, sdp: d.arg_str_s(s, a, 5)? },
                3 => Op::SetRemote { kind: a3, sdp: d.arg_str_s(s, a, 5)? },
                5 => Op::Stats,
                _ => {
                    let mid = d.arg_str_s(s, a, 5)?;
                    Op::AddCandidate(RTCIceCandidateInit { candidate: a3, sdp_mid: (!mid.is_empty()).then_some(mid), sdp_mline_index: opt(s, 6), ..RTCIceCandidateInit::default() })
                }
            };
            Cmd::Op { id, req, op }
        }
        2 => Cmd::AddTransceiver { id, kind: d.arg_str_s(s, a, 2)?, direction: d.arg_str_s(s, a, 3)?, ssrc: num(s, 4) as u32, stream: d.arg_str_s(s, a, 5)?, track: d.arg_str_s(s, a, 6)?, remote: num(s, 7) == 1.0 },
        3 => {
            let neg = opt(s, 8);
            Cmd::CreateChannel { id, dc: num(s, 2) as u32, label: d.arg_str_s(s, a, 3)?, ordered: num(s, 4) != 0.0, max_retransmits: opt(s, 5), max_packet_life_time: opt(s, 6), protocol: d.arg_str_s(s, a, 7)?, negotiated: neg }
        }
        4 => {
            let v = arg_s::<E>(s, a, 3);
            let (text, data) = if matches!(s.type_of(v), Type::String) { (true, d.string_arg_s(s, v)?.into_bytes()) } else { (false, s.bytes(v).map(<[u8]>::to_vec).unwrap_or_default()) };
            s.charge((data.len() / 64) as u64)?;
            Cmd::ChannelSend { id, dc: num(s, 2) as u32, data, text }
        }
        5 => Cmd::ChannelClose { id, dc: num(s, 2) as u32 },
        13 => Cmd::Microphone { id, index: opt(s, 2).map(usize::from) },
        9 => Cmd::Camera { id, index: num(s, 2) as usize, on: num(s, 3) == 1.0 },
        8 => Cmd::SetDirection { id, index: num(s, 2) as usize, direction: d.arg_str_s(s, a, 3)? },
        _ => {
            page.cbs.retain(|c| c.0 != id);
            Cmd::Close { id }
        }
    };
    if let Some(c) = &page.calls {
        c.send(cmd);
    }
    Ok(s.undefined())
}

/// Capture and Permissions.query share the same origin decision.
pub(crate) fn granted<E: Eng>(d: &Dom<E>, name: &str) -> bool {
    use crate::browser_navigation::Permission;
    if !crate::browser_basics::secure(d) {
        return false;
    }
    let origin = crate::browser_basics::doc_origin(d);
    let decision = d.nav.s.borrow().store.permission(&origin, name);
    if decision == Some(Permission::Denied) {
        return false;
    }
    if name == "microphone" {
        let emulation = d.emu.borrow();
        if let Some(fake) = emulation.as_ref().and_then(|e| e.microphone.as_ref()) {
            return fake.origin == origin;
        }
        if TEST.load(Ordering::Relaxed) {
            return true;
        }
    }
    decision == Some(Permission::Granted)
}

/// Apply a change of the stored grant to an active call.
pub(crate) fn refresh_permissions<E: Eng>(d: &Dom<E>) {
    let mut page = d.fetch.webrtc.borrow_mut();
    if page.calls.is_none() {
        return;
    }
    let grants = (granted(d, "microphone"), granted(d, "camera"));
    if page.grants != grants {
        page.grants = grants;
        page.calls.as_ref().expect("checked above").send(Cmd::Permission { microphone: grants.0, camera: grants.1 });
    }
}

/// The granted camera's name, or 1 for a refusal and 3 when there is no camera.
fn camera<E: Eng>(d: &Dom<E>) -> Result<String, f64> {
    if !granted(d, "camera") {
        return Err(1.0);
    }
    bare_rtc::camera::find().map(|c| c.1).ok_or(3.0)
}

/// Give the page what the call thread sent: one task for each event, with a microtask checkpoint. `Browser::run_streams` calls it.
pub(crate) fn run<E: Eng>(dom: &Dom<E>, it: &mut E::Vm) -> R<E, usize> {
    let evs: Vec<(E::Raw, Event)> = {
        let mut page = dom.fetch.webrtc.borrow_mut();
        page.pull();
        let got = std::mem::take(&mut page.got);
        got.into_iter()
            .filter_map(|e| {
                let id = match &e {
                    Event::Reply { id, .. } | Event::Candidate { id, .. } | Event::State { id, .. } | Event::Track { id, .. } | Event::Channel { id, .. } | Event::ChannelOpen { id, .. } | Event::ChannelMessage { id, .. } | Event::ChannelClose { id, .. } | Event::Sctp { id, .. } | Event::Rtp { id, .. } | Event::Error { id, .. } => *id,
                };
                if matches!(e, Event::Rtp { .. }) {
                    return None;
                }
                let cb = &page.cbs.iter().find(|c| c.0 == id)?.1;
                Some((it.persistent_value(cb), e))
            })
            .collect()
    };
    let n = evs.len();
    for (cb, e) in evs {
        it.host_scope_o(|it| {
            run_one::<E>(it, cb, e)?;
            it.host_checkpoint().map(|_| ())
        })?;
    }
    Ok(n)
}

fn run_one<E: Eng>(it: &mut E::Vm, cb: E::Raw, e: Event) -> R<E, ()> {
    crate::browser_scoped::run::<E, ()>(it, |s| {
        let f = s.engine().raw_local(&cb);
        let args = match e {
            Event::Reply { req, result, .. } => {
                let (err, kind, body) = match result {
                    Ok(Answer::Done) => (s.null(), s.string("")?, s.string("")?),
                    Ok(Answer::Sdp(k, sdp)) => (s.null(), s.string(&k)?, s.string(&sdp)?),
                    Err(e) => (s.string(&e)?, s.string("")?, s.string("")?),
                    Ok(Answer::Stats(audio)) => {
                        let mut entries = Vec::with_capacity(audio.len());
                        for a in audio {
                            let entry = s.new_object()?;
                            let id = s.string(&format!("inbound-audio-{}", a.ssrc))?;
                            let kind = s.string("audio")?;
                            let rtp = s.string("inbound-rtp")?;
                            s.set_str(entry, "id", id)?;
                            s.set_str(entry, "type", rtp)?;
                            s.set_str(entry, "kind", kind)?;
                            for (name, value) in [
                                ("ssrc", f64::from(a.ssrc)), ("packetsReceived", a.packets as f64),
                                ("bytesReceived", a.bytes as f64), ("audioLevel", a.level),
                                ("totalAudioEnergy", a.energy), ("totalSamplesDuration", a.samples as f64 / 48000.0),
                            ] {
                                let value = s.number(value);
                                s.set_str(entry, name, value)?;
                            }
                            entries.push(entry);
                        }
                        (s.null(), s.string("stats")?, s.new_array(&entries)?)
                    }
                };
                vec![s.number(0.0), s.number(f64::from(req)), err, kind, body]
            }
            Event::Candidate { candidate: None, .. } => vec![s.number(1.0), s.null()],
            Event::Candidate { candidate: Some(c), .. } => {
                let mid = s.string(c.sdp_mid.as_deref().unwrap_or(""))?;
                vec![s.number(1.0), s.string(&c.candidate)?, mid, s.number(c.sdp_mline_index.map_or(-1.0, f64::from))]
            }
            Event::State { kind, state, .. } => vec![s.number(2.0), s.string(kind)?, s.string(&state)?],
            Event::Track { track, mid, streams, .. } => vec![s.number(3.0), s.string(&track)?, s.string(&mid)?, s.string(&streams.join(" "))?],
            Event::Channel { dc, chan, label, protocol, ordered, .. } => vec![s.number(4.0), s.number(dc.map_or(-1.0, f64::from)), s.number(chan as f64), s.string(&label)?, s.string(&protocol)?, s.boolean(ordered)],
            Event::ChannelOpen { chan, .. } => vec![s.number(5.0), s.number(chan as f64)],
            Event::ChannelMessage { chan, data, text, .. } => {
                s.charge((data.len() / 64) as u64)?;
                let v = if text { s.string(&String::from_utf8_lossy(&data))? } else { s.new_array_buffer(data)? };
                vec![s.number(6.0), s.number(chan as f64), v]
            }
            Event::ChannelClose { chan, .. } => vec![s.number(7.0), s.number(chan as f64)],
            Event::Sctp { state, size, channels, .. } => vec![
                s.number(9.0), s.string(&state.to_string())?, match size { Some(n) => s.number(f64::from(n)), None => s.null() },
                match channels { Some(n) => s.number(f64::from(n)), None => s.null() },
            ],
            Event::Error { error, .. } => vec![s.number(8.0), s.string(&error)?],
            Event::Rtp { .. } => return Ok(()),
        };
        let undef = s.undefined();
        s.call(f, undef, &args)?;
        Ok(())
    })
}
