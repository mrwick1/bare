//! A parser of fragmented MP4 (ISO BMFF) for Media Source Extensions: the byte stream format "ISO BMFF" of the MSE registry.
//!
//! `push` takes bytes in any chunks. An init segment (`moov`) gives the tracks; each `moof` and the `mdat` after it give the samples, with times in
//! microseconds. Sample offsets count from the start of the `moof` (`default-base-is-moof`, the only base that MSE streams use). Edit lists,
//! encryption and `base_data_offset` are not read.

use crate::Codec;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video,
    Audio,
}

/// A track of the init segment.
#[derive(Debug, Clone)]
pub struct Track {
    pub id: u32,
    pub kind: Kind,
    pub codec: Codec,
    /// The codec configuration for the decoder: `avcC`, `av1C`, the AudioSpecificConfig of `esds`, or an `OpusHead` made from `dOps`.
    pub extra: Vec<u8>,
    pub timescale: u32,
    pub width: u32,
    pub height: u32,
    pub rate: u32,
    pub channels: u32,
}

/// A coded frame. Times are in microseconds. `at` is the range of its bytes in `Media::bytes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    pub track: u32,
    pub pts: i64,
    pub dts: i64,
    pub dur: i64,
    pub key: bool,
    pub at: Range<usize>,
}

/// The samples of one fragment and the bytes they point into (the `moof` and the `mdat`).
#[derive(Debug)]
pub struct Media {
    pub bytes: Vec<u8>,
    pub samples: Vec<Sample>,
}

#[derive(Debug)]
pub enum Event {
    Init(Vec<Track>),
    Media(Media),
}

/// The defaults of a track from `trex`, and its timescale.
#[derive(Clone, Copy, Default)]
struct Defaults {
    id: u32,
    timescale: u32,
    dur: u32,
    size: u32,
    flags: u32,
}

#[derive(Default)]
pub struct Parser {
    buf: Vec<u8>,
    tracks: Vec<Defaults>,
}

fn u16_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?) as u32)
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// The size and type of the box at the start of `b`, and the length of its header. `None` when the header is not complete.
fn header(b: &[u8]) -> Option<(usize, [u8; 4], usize)> {
    let size = u32_at(b, 0)? as u64;
    let kind: [u8; 4] = b.get(4..8)?.try_into().ok()?;
    match size {
        1 => Some((u64_at(b, 8)? as usize, kind, 16)),
        0 => Some((usize::MAX, kind, 8)),
        n => Some((n as usize, kind, 8)),
    }
}

/// The child boxes of `b`: (type, payload).
fn boxes(b: &[u8]) -> impl Iterator<Item = (&[u8; 4], &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let (size, _, h) = header(&b[at..])?;
        let end = if size == usize::MAX { b.len() } else { at.checked_add(size)? };
        if size < h || end > b.len() {
            return None;
        }
        let kind = b[at + 4..at + 8].try_into().ok()?;
        let payload = &b[at + h..end];
        at = end;
        Some((kind, payload))
    })
}

fn child<'a>(b: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(b).find(|(k, _)| *k == kind).map(|(_, p)| p)
}

fn path<'a>(mut b: &'a [u8], kinds: &[&[u8; 4]]) -> Option<&'a [u8]> {
    for k in kinds {
        b = child(b, k)?;
    }
    Some(b)
}

fn us(ticks: i64, timescale: u32) -> i64 {
    (ticks as i128 * 1_000_000 / timescale.max(1) as i128) as i64
}

impl Parser {
    /// Add bytes. Gives the init segments and fragments that are now complete. An error is a broken stream (MSE: an append error).
    pub fn push(&mut self, data: &[u8]) -> Result<Vec<Event>, String> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            let Some((size, kind, h)) = header(&self.buf) else { break };
            if size < h || size == usize::MAX {
                return Err(format!("mp4: bad size of box {}", String::from_utf8_lossy(&kind)));
            }
            // A fragment is the `moof` with the `mdat` after it.
            let end = if &kind == b"moof" {
                let Some((msize, mkind, _)) = header(self.buf.get(size..).unwrap_or(&[])) else { break };
                if &mkind != b"mdat" {
                    return Err("mp4: a moof without an mdat after it".into());
                }
                size.checked_add(msize).ok_or("mp4: bad size")?
            } else {
                size
            };
            if self.buf.len() < end {
                break;
            }
            let bytes: Vec<u8> = self.buf.drain(..end).collect();
            match &kind {
                b"moov" => out.push(Event::Init(self.init(&bytes[h..])?)),
                b"moof" => out.push(Event::Media(Media { samples: self.fragment(&bytes[h..size], bytes.len())?, bytes })),
                _ => {}
            }
        }
        Ok(out)
    }

    fn init(&mut self, moov: &[u8]) -> Result<Vec<Track>, String> {
        let trex: Vec<&[u8]> = child(moov, b"mvex").map(|m| boxes(m).filter(|(k, _)| *k == b"trex").map(|(_, p)| p).collect()).unwrap_or_default();
        let (mut tracks, mut defaults) = (Vec::new(), Vec::new());
        for (_, trak) in boxes(moov).filter(|(k, _)| *k == b"trak") {
            let Some(t) = track(trak) else { continue };
            let mut d = Defaults { id: t.id, timescale: t.timescale, ..Defaults::default() };
            if let Some(x) = trex.iter().find(|x| u32_at(x, 4) == Some(t.id)) {
                (d.dur, d.size, d.flags) = (u32_at(x, 12).unwrap_or(0), u32_at(x, 16).unwrap_or(0), u32_at(x, 20).unwrap_or(0));
            }
            defaults.push(d);
            tracks.push(t);
        }
        if tracks.is_empty() {
            return Err("mp4: no audio or video track of a supported codec".into());
        }
        self.tracks = defaults;
        Ok(tracks)
    }

    fn fragment(&self, moof: &[u8], len: usize) -> Result<Vec<Sample>, String> {
        let mut out = Vec::new();
        for (_, traf) in boxes(moof).filter(|(k, _)| *k == b"traf") {
            let tfhd = child(traf, b"tfhd").ok_or("mp4: traf without tfhd")?;
            let fl = u32_at(tfhd, 0).unwrap_or(0) & 0xff_ffff;
            let id = u32_at(tfhd, 4).unwrap_or(0);
            let Some(mut d) = self.tracks.iter().find(|d| d.id == id).copied() else { continue };
            let mut at = 8;
            for (bit, len) in [(0x1, 8), (0x2, 4), (0x8, 4), (0x10, 4), (0x20, 4)] {
                if fl & bit != 0 {
                    let v = u32_at(tfhd, at).unwrap_or(0);
                    match bit {
                        0x8 => d.dur = v,
                        0x10 => d.size = v,
                        0x20 => d.flags = v,
                        _ => {}
                    }
                    at += len;
                }
            }
            let mut dts = match child(traf, b"tfdt") {
                Some(t) if t.first() == Some(&1) => u64_at(t, 4).unwrap_or(0) as i64,
                Some(t) => u32_at(t, 4).unwrap_or(0) as i64,
                None => 0,
            };
            for (_, trun) in boxes(traf).filter(|(k, _)| *k == b"trun") {
                let (version, fl) = (trun.first().copied().unwrap_or(0), u32_at(trun, 0).unwrap_or(0) & 0xff_ffff);
                let n = u32_at(trun, 4).unwrap_or(0);
                let mut at = 8;
                let mut data = 0usize;
                if fl & 0x1 != 0 {
                    data = u32_at(trun, at).unwrap_or(0) as i32 as usize;
                    at += 4;
                }
                let first = (fl & 0x4 != 0).then(|| u32_at(trun, at)).flatten();
                at += if fl & 0x4 != 0 { 4 } else { 0 };
                for i in 0..n {
                    let mut field = |bit: u32, default: u32| {
                        if fl & bit == 0 {
                            return Some(default);
                        }
                        let v = u32_at(trun, at);
                        at += 4;
                        v
                    };
                    let dur = field(0x100, d.dur).ok_or("mp4: short trun")?;
                    let size = field(0x200, d.size).ok_or("mp4: short trun")? as usize;
                    let flags = field(0x400, if i == 0 { first.unwrap_or(d.flags) } else { d.flags }).ok_or("mp4: short trun")?;
                    let cto = field(0x800, 0).ok_or("mp4: short trun")?;
                    let cto = if version == 0 { cto as i64 } else { cto as i32 as i64 };
                    // The data offset counts from the first byte of the moof box, which is the first byte of `Media::bytes`.
                    let start = data;
                    if start.checked_add(size).is_none_or(|end| end > len) {
                        return Err("mp4: a sample is outside its fragment".into());
                    }
                    out.push(Sample {
                        track: id,
                        pts: us(dts + cto, d.timescale),
                        dts: us(dts, d.timescale),
                        dur: us(dur as i64, d.timescale),
                        key: flags & 0x1_0000 == 0,
                        at: start..start + size,
                    });
                    data += size;
                    dts += dur as i64;
                }
            }
        }
        Ok(out)
    }
}

/// A track of a supported codec, from its `trak` box.
fn track(trak: &[u8]) -> Option<Track> {
    let tkhd = child(trak, b"tkhd")?;
    let id = u32_at(tkhd, if *tkhd.first()? == 1 { 20 } else { 12 })?;
    let mdia = child(trak, b"mdia")?;
    let mdhd = child(mdia, b"mdhd")?;
    let timescale = u32_at(mdhd, if *mdhd.first()? == 1 { 20 } else { 12 })?;
    let kind = match child(mdia, b"hdlr")?.get(8..12)? {
        b"vide" => Kind::Video,
        b"soun" => Kind::Audio,
        _ => return None,
    };
    let stsd = path(mdia, &[b"minf", b"stbl", b"stsd"])?;
    let (entry_kind, entry) = boxes(stsd.get(8..)?).next()?;
    let mut t = Track { id, kind, codec: Codec::H264, extra: Vec::new(), timescale, width: 0, height: 0, rate: 0, channels: 0 };
    match kind {
        Kind::Video => {
            (t.width, t.height) = (u16_at(entry, 24)?, u16_at(entry, 26)?);
            let kids = entry.get(78..)?;
            (t.codec, t.extra) = match entry_kind {
                b"avc1" | b"avc3" => (Codec::H264, child(kids, b"avcC")?.to_vec()),
                b"vp09" => (Codec::Vp9, Vec::new()),
                b"av01" => (Codec::Av1, child(kids, b"av1C")?.to_vec()),
                _ => return None,
            };
        }
        Kind::Audio => {
            (t.channels, t.rate) = (u16_at(entry, 16)?, u32_at(entry, 24)? >> 16);
            let kids = entry.get(28..)?;
            (t.codec, t.extra) = match entry_kind {
                b"mp4a" => (Codec::Aac, esds_config(child(kids, b"esds")?)?),
                b"Opus" => (Codec::Opus, opus_head(child(kids, b"dOps")?)?),
                _ => return None,
            };
        }
    }
    Some(t)
}

/// The AudioSpecificConfig in an `esds` box: the DecoderSpecificInfo (tag 5) inside the ES descriptor (tag 3) and the DecoderConfig (tag 4).
fn esds_config(esds: &[u8]) -> Option<Vec<u8>> {
    let mut b = esds.get(4..)?;
    loop {
        let tag = *b.first()?;
        let (mut len, mut at) = (0usize, 1);
        loop {
            let c = *b.get(at)?;
            len = len << 7 | (c & 0x7f) as usize;
            at += 1;
            if c & 0x80 == 0 {
                break;
            }
        }
        let body = b.get(at..at + len)?;
        b = match tag {
            3 => {
                let fl = *body.get(2)?;
                body.get(3 + if fl & 0x80 != 0 { 2 } else { 0 } + if fl & 0x40 != 0 { 1 + *body.get(3)? as usize } else { 0 } + if fl & 0x20 != 0 { 2 } else { 0 }..)?
            }
            4 => body.get(13..)?,
            5 => return Some(body.to_vec()),
            _ => b.get(at + len..)?,
        };
    }
}

/// An `OpusHead` (little endian, as in Ogg) from a `dOps` box (big endian).
fn opus_head(d: &[u8]) -> Option<Vec<u8>> {
    let mut h = b"OpusHead".to_vec();
    h.push(1);
    h.push(*d.get(1)?);
    h.extend_from_slice(&(u16_at(d, 2)? as u16).to_le_bytes());
    h.extend_from_slice(&u32_at(d, 4)?.to_le_bytes());
    h.extend_from_slice(&(u16_at(d, 8)? as u16).to_le_bytes());
    h.extend_from_slice(d.get(10..)?);
    Some(h)
}
