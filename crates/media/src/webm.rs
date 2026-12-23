//! A parser of WebM for Media Source Extensions: the byte stream format "WebM" of the MSE registry. It gives the same events as `mp4::Parser`.
//!
//! `push` takes bytes in any chunks. The `Segment` and `Cluster` elements are read as open containers, so their size may be unknown (a live
//! stream). `Tracks` gives `Event::Init`; the blocks of each push give one `Event::Media`. The block time is the presentation time; WebM has no
//! decode time, so `dts` equals `pts`. Laced blocks are an error (WebM video and Opus do not lace).

use crate::Codec;
use crate::mp4::{Event, Kind, Media, Sample, Track};

const SEGMENT: u32 = 0x1853_8067;
const CLUSTER: u32 = 0x1F43_B675;
const INFO: u32 = 0x1549_A966;
const TRACKS: u32 = 0x1654_AE6B;
const TIMECODE: u32 = 0xE7;
const SIMPLE_BLOCK: u32 = 0xA3;
const BLOCK_GROUP: u32 = 0xA0;

/// Larger elements are refused, not buffered. A cluster is read block by block, so only one block must fit.
const MAX_ELEMENT: u64 = 32 << 20;

pub struct Parser {
    buf: Vec<u8>,
    /// Nanoseconds per tick of the block times (`TimecodeScale`).
    scale: u64,
    cluster: i64,
    /// The tracks: number and default duration in microseconds.
    tracks: Vec<(u32, i64)>,
    /// Per track: the time of its last block.
    prev: Vec<(u32, i64)>,
}

impl Default for Parser {
    fn default() -> Parser {
        Parser { buf: Vec::new(), scale: 1_000_000, cluster: 0, tracks: Vec::new(), prev: Vec::new() }
    }
}

/// A variable-size integer: its value (with the length marker removed when `mask`) and its length. `None` when it is not complete.
fn vint(b: &[u8], mask: bool) -> Option<Result<(u64, usize), String>> {
    let first = *b.first()?;
    if first == 0 {
        return Some(Err("webm: bad variable-size integer".into()));
    }
    let n = first.leading_zeros() as usize + 1;
    let bytes = b.get(..n)?;
    let mut v = if mask { (first as u64) & (0xff >> n) } else { first as u64 };
    for &c in &bytes[1..] {
        v = v << 8 | c as u64;
    }
    Some(Ok((v, n)))
}

/// The id, the size (`None` when unknown) and the header length of the element at the start of `b`.
fn element(b: &[u8]) -> Option<Result<(u32, Option<u64>, usize), String>> {
    let (id, n) = match vint(b, false)? {
        Ok(v) => v,
        Err(e) => return Some(Err(e)),
    };
    let (size, m) = match vint(&b[n..], true)? {
        Ok(v) => v,
        Err(e) => return Some(Err(e)),
    };
    let unknown = size == (1u64 << (7 * m)) - 1;
    Some(Ok((id as u32, (!unknown).then_some(size), n + m)))
}

/// The children of a complete element: (id, payload).
fn children(mut b: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    std::iter::from_fn(move || {
        let (id, size, h) = element(b)?.ok()?;
        let end = h.checked_add(size? as usize)?;
        let body = b.get(h..end)?;
        b = &b[end..];
        Some((id, body))
    })
}

fn uint(b: &[u8]) -> u64 {
    b.iter().take(8).fold(0, |v, &c| v << 8 | c as u64)
}

fn float(b: &[u8]) -> f64 {
    match b.len() {
        4 => f32::from_bits(uint(b) as u32) as f64,
        8 => f64::from_bits(uint(b)),
        _ => 0.0,
    }
}

impl Parser {
    /// Add bytes. Gives the init segments and the blocks that are now complete. An error is a broken stream (MSE: an append error).
    pub fn push(&mut self, data: &[u8]) -> Result<Vec<Event>, String> {
        self.buf.extend_from_slice(data);
        let (mut out, mut media) = (Vec::new(), Media { bytes: Vec::new(), samples: Vec::new() });
        let mut at = 0;
        while let Some(e) = element(&self.buf[at..]) {
            let (id, size, h) = e?;
            // The open containers: go into them.
            if id == SEGMENT || id == CLUSTER {
                at += h;
                continue;
            }
            let size = size.ok_or("webm: an element of unknown size")?;
            if size > MAX_ELEMENT {
                return Err(format!("webm: element {id:#x} is too large ({size} bytes)"));
            }
            let end = at + h + size as usize;
            if self.buf.len() < end {
                break;
            }
            let body = &self.buf[at + h..end];
            match id {
                INFO => {
                    if let Some((_, s)) = children(body).find(|(i, _)| *i == 0x2A_D7B1) {
                        self.scale = uint(s).max(1);
                    }
                }
                TRACKS => {
                    let tracks: Vec<Track> = children(body).filter(|(i, _)| *i == 0xAE).filter_map(|(_, t)| track(t)).collect();
                    if tracks.is_empty() {
                        return Err("webm: no audio or video track of a supported codec".into());
                    }
                    let entries = children(body).filter(|(i, _)| *i == 0xAE);
                    self.tracks = entries
                        .filter_map(|(_, t)| {
                            let n = children(t).find(|(i, _)| *i == 0xD7).map(|(_, v)| uint(v) as u32)?;
                            let dur = children(t).find(|(i, _)| *i == 0x23_E383).map_or(0, |(_, v)| uint(v) as i64 / 1000);
                            Some((n, dur))
                        })
                        .collect();
                    out.push(Event::Init(tracks));
                }
                TIMECODE => self.cluster = uint(body) as i64,
                SIMPLE_BLOCK => self.block(body, None, &mut media)?,
                BLOCK_GROUP => {
                    let block = children(body).find(|(i, _)| *i == 0xA1).ok_or("webm: a block group without a block")?.1;
                    let dur = children(body).find(|(i, _)| *i == 0x9B).map(|(_, v)| uint(v) as i64);
                    let key = !children(body).any(|(i, _)| i == 0xFB);
                    self.block(block, Some((dur, key)), &mut media)?;
                }
                _ => {}
            }
            at = end;
        }
        self.buf.drain(..at);
        self.fill_durations(&mut media);
        if !media.samples.is_empty() {
            out.push(Event::Media(media));
        }
        Ok(out)
    }

    /// A block with no duration (no `DefaultDuration` and no `BlockDuration`, as in YouTube's Opus) lasts until the next block of its track. The
    /// last one of a push takes the time since the block before it.
    fn fill_durations(&mut self, media: &mut Media) {
        // From the end: the time of the next block of each track.
        let mut next: Vec<(u32, i64)> = Vec::new();
        for s in media.samples.iter_mut().rev() {
            match next.iter_mut().find(|n| n.0 == s.track) {
                Some(n) => {
                    if s.dur == 0 {
                        s.dur = n.1 - s.pts;
                    }
                    n.1 = s.pts;
                }
                None => next.push((s.track, s.pts)),
            }
        }
        for s in &mut media.samples {
            match self.prev.iter_mut().find(|p| p.0 == s.track) {
                Some(p) => {
                    if s.dur == 0 {
                        s.dur = s.pts - p.1;
                    }
                    p.1 = s.pts;
                }
                None => self.prev.push((s.track, s.pts)),
            }
        }
    }

    /// One block. `group`: the duration and key flag of a `BlockGroup`.
    fn block(&self, b: &[u8], group: Option<(Option<i64>, bool)>, media: &mut Media) -> Result<(), String> {
        let (track, n) = vint(b, true).ok_or("webm: short block")??;
        let head = b.get(n..n + 3).ok_or("webm: short block")?;
        let flags = head[2];
        if flags & 0x06 != 0 {
            return Err("webm: laced blocks are not supported".into());
        }
        let Some(&(_, default)) = self.tracks.iter().find(|t| t.0 == track as u32) else { return Ok(()) };
        let ticks = self.cluster + i16::from_be_bytes([head[0], head[1]]) as i64;
        let us = |t: i64| (t as i128 * self.scale as i128 / 1000) as i64;
        let (dur, key) = match group {
            Some((d, key)) => (d.map_or(default, us), key),
            None => (default, flags & 0x80 != 0),
        };
        let start = media.bytes.len();
        media.bytes.extend_from_slice(&b[n + 3..]);
        let pts = us(ticks);
        media.samples.push(Sample { track: track as u32, pts, dts: pts, dur, key, at: start..media.bytes.len() });
        Ok(())
    }
}

/// A track of a supported codec, from its `TrackEntry`.
fn track(t: &[u8]) -> Option<Track> {
    let get = |id: u32| children(t).find(|(i, _)| *i == id).map(|(_, v)| v);
    let id = uint(get(0xD7)?) as u32;
    let kind = match uint(get(0x83)?) {
        1 => Kind::Video,
        2 => Kind::Audio,
        _ => return None,
    };
    let codec = match get(0x86)? {
        b"V_MPEG4/ISO/AVC" => Codec::H264,
        b"V_VP9" => Codec::Vp9,
        b"V_AV1" => Codec::Av1,
        b"A_AAC" => Codec::Aac,
        b"A_OPUS" => Codec::Opus,
        _ => return None,
    };
    let extra = get(0x63A2).map(<[u8]>::to_vec).unwrap_or_default();
    let mut tr = Track { id, kind, codec, extra, timescale: 1_000_000, width: 0, height: 0, rate: 0, channels: 0 };
    if let Some(v) = get(0xE0) {
        for (i, x) in children(v) {
            match i {
                0xB0 => tr.width = uint(x) as u32,
                0xBA => tr.height = uint(x) as u32,
                _ => {}
            }
        }
    }
    if let Some(a) = get(0xE1) {
        for (i, x) in children(a) {
            match i {
                0xB5 => tr.rate = float(x) as u32,
                0x9F => tr.channels = uint(x) as u32,
                _ => {}
            }
        }
    }
    Some(tr)
}
