//! The model of a `SourceBuffer` (Media Source Extensions, "coded frame processing"), with no JavaScript: the bytes go into a parser, and the
//! coded frames go into one store per track. Times are in microseconds.
//!
//! - `offset` (`timestampOffset`) moves each frame. `window` (the append window) drops frames outside it. After a drop, a discontinuity, a
//!   `remove` or a new init segment, a track takes no frame until a key frame.
//! - A frame that overlaps stored frames replaces them, with the frames that depend on them (up to the next key frame in decode order).
//! - `sequence` mode puts each media segment right after the last one.
//! - Frames keep their bytes in shared chunks (one per fragment), with no copy.

use crate::mime::Container;
use crate::mp4::{self, Event, Track};
use crate::webm;
use std::ops::Range;
use std::sync::Arc;

pub struct Coded {
    pub pts: i64,
    pub dts: i64,
    pub dur: i64,
    pub key: bool,
    pub chunk: Arc<[u8]>,
    pub at: Range<usize>,
}

impl Coded {
    pub fn bytes(&self) -> &[u8] {
        &self.chunk[self.at.clone()]
    }
}

pub struct TrackBuf {
    pub track: Track,
    /// In decode order.
    pub frames: Vec<Coded>,
    need_key: bool,
    last_dts: Option<i64>,
    last_dur: i64,
}

enum Demux {
    Mp4(mp4::Parser),
    Webm(webm::Parser),
}

pub struct SourceBuf {
    demux: Demux,
    container: Container,
    pub tracks: Vec<TrackBuf>,
    pub offset: i64,
    pub window: (i64, i64),
    pub sequence: bool,
    /// The end of the last media segment, for `sequence` mode.
    group_end: Option<i64>,
}

fn demux(c: Container) -> Demux {
    match c {
        Container::Mp4 => Demux::Mp4(mp4::Parser::default()),
        Container::Webm => Demux::Webm(webm::Parser::default()),
    }
}

impl SourceBuf {
    pub fn new(c: Container) -> SourceBuf {
        SourceBuf { demux: demux(c), container: c, tracks: Vec::new(), offset: 0, window: (0, i64::MAX), sequence: false, group_end: None }
    }

    /// Parse `data`. Gives the tracks of the last init segment in it, if any.
    pub fn append(&mut self, data: &[u8]) -> Result<Option<Vec<Track>>, String> {
        let events = match &mut self.demux {
            Demux::Mp4(p) => p.push(data)?,
            Demux::Webm(p) => p.push(data)?,
        };
        let mut init = None;
        for e in events {
            match e {
                Event::Init(tracks) => {
                    for t in &tracks {
                        match self.tracks.iter_mut().find(|b| b.track.id == t.id) {
                            Some(b) => {
                                b.track = t.clone();
                                b.need_key = true;
                            }
                            None => self.tracks.push(TrackBuf { track: t.clone(), frames: Vec::new(), need_key: true, last_dts: None, last_dur: 0 }),
                        }
                    }
                    init = Some(tracks);
                }
                Event::Media(m) => self.media(m),
            }
        }
        Ok(init)
    }

    fn media(&mut self, m: mp4::Media) {
        if self.sequence
            && let Some(first) = m.samples.iter().map(|s| s.pts).min()
        {
            if let Some(end) = self.group_end {
                self.offset = end - first;
            }
        }
        let chunk: Arc<[u8]> = m.bytes.into();
        let mut end = self.group_end.unwrap_or(i64::MIN);
        for i in 0..self.tracks.len() {
            let id = self.tracks[i].track.id;
            let mut new = Vec::new();
            for s in m.samples.iter().filter(|s| s.track == id) {
                let (pts, dts) = (s.pts + self.offset, s.dts + self.offset);
                let t = &mut self.tracks[i];
                // A gap or a step back in decode time: every track starts a new group at a key frame.
                if t.last_dts.is_some_and(|l| dts < l || dts - l > 2 * t.last_dur.max(1)) {
                    for t in self.tracks.iter_mut() {
                        t.last_dts = None;
                        t.need_key = true;
                    }
                }
                let t = &mut self.tracks[i];
                if pts < self.window.0 || pts.saturating_add(s.dur) > self.window.1 {
                    t.need_key = true;
                    continue;
                }
                if t.need_key && !s.key {
                    continue;
                }
                t.need_key = false;
                t.last_dts = Some(dts);
                t.last_dur = s.dur;
                end = end.max(pts + s.dur);
                new.push(Coded { pts, dts, dur: s.dur, key: s.key, chunk: chunk.clone(), at: s.at.clone() });
            }
            if !new.is_empty() {
                let lo = new.iter().map(|f| f.pts).min().expect("not empty");
                let hi = new.iter().map(|f| f.pts + f.dur).max().expect("not empty");
                let t = &mut self.tracks[i];
                cut(&mut t.frames, lo, hi);
                let at = t.frames.partition_point(|f| f.dts < new[0].dts);
                t.frames.splice(at..at, new);
            }
        }
        if end != i64::MIN {
            self.group_end = Some(end);
        }
    }

    /// The buffered ranges: the ranges that every track has.
    pub fn buffered(&self) -> Vec<(i64, i64)> {
        let mut all = self.tracks.iter().filter(|t| !t.frames.is_empty()).map(ranges);
        let Some(mut acc) = all.next() else { return Vec::new() };
        for r in all {
            acc = intersect(&acc, &r);
        }
        acc
    }

    /// `remove(start, end)`: the frames with a presentation time in the range, and the frames that depend on them.
    pub fn remove(&mut self, start: i64, end: i64) {
        for t in &mut self.tracks {
            cut(&mut t.frames, start, end);
            t.need_key = true;
            t.last_dts = None;
        }
    }

    /// `abort()` and `changeType`: a new parser. The stored frames stay.
    pub fn reset_parser(&mut self, c: Option<Container>) {
        self.container = c.unwrap_or(self.container);
        self.demux = demux(self.container);
        for t in &mut self.tracks {
            t.need_key = true;
            t.last_dts = None;
        }
        self.group_end = None;
    }

    /// The bytes of the stored frames.
    pub fn bytes(&self) -> usize {
        self.tracks.iter().flat_map(|t| &t.frames).map(|f| f.at.len()).sum()
    }

    /// Free `need` bytes from the oldest groups that end before the group of `now`. True when enough was freed.
    pub fn evict(&mut self, now: i64, need: usize) -> bool {
        let mut freed = 0;
        for t in &mut self.tracks {
            // The key frame of the group that holds `now`: everything before it can go.
            let keep = t.frames.iter().filter(|f| f.key && f.pts <= now).map(|f| f.dts).max().unwrap_or(i64::MIN);
            let n = t.frames.partition_point(|f| f.dts < keep);
            freed += t.frames.drain(..n).map(|f| f.at.len()).sum::<usize>();
        }
        freed >= need
    }
}

/// Take the frames with a presentation time in `lo..hi`, and the frames after each of them in decode order up to the next key frame.
fn cut(frames: &mut Vec<Coded>, lo: i64, hi: i64) {
    let mut dead = false;
    frames.retain(|f| {
        if f.pts >= lo && f.pts < hi {
            dead = true;
            return false;
        }
        if f.key {
            dead = false;
        }
        !dead
    });
}

/// The ranges of one track. Frames closer than two frame durations join (a frame may be missing at a splice).
fn ranges(t: &TrackBuf) -> Vec<(i64, i64)> {
    let mut v: Vec<(i64, i64)> = t.frames.iter().map(|f| (f.pts, f.pts + f.dur)).collect();
    v.sort_unstable();
    let mut out: Vec<(i64, i64)> = Vec::new();
    for (s, e) in v {
        match out.last_mut() {
            Some(l) if s <= l.1 + 2 * (e - s).max(1) => l.1 = l.1.max(e),
            _ => out.push((s, e)),
        }
    }
    out
}

pub fn intersect(a: &[(i64, i64)], b: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        let (s, e) = (a[i].0.max(b[j].0), a[i].1.min(b[j].1));
        if s < e {
            out.push((s, e));
        }
        if a[i].1 < b[j].1 { i += 1 } else { j += 1 }
    }
    out
}
