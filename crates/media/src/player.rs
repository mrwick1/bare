//! Playback of the frames of `SourceBuf`s (`docs/internal/design-media.md`, part 4).
//!
//! - One audio thread decodes the audio track and writes it to the sink. Its position is the clock: the end of the written sound less the
//!   latency of the sink. A write blocks while the sink is full, so the sink paces the thread.
//! - One video thread decodes the video track up to `AHEAD` frames before the clock, scaled to the display size, and shows the newest
//!   frame that is due. With no audio track the video thread keeps the clock from the monotonic clock.
//! - At the end of the buffered data the threads wait: the clock stops. A pause stops the writes; the sound in the sink plays out.
//! - A seek moves the clock, and each thread starts again at the key frame before the target and drops the frames before it.
//! - The threads stop when the player drops.

use crate::audio_out::AudioOut;
use crate::mp4::Kind;
use crate::source::SourceBuf;
use crate::{AudioDecoder, Frame, OUT_CHANNELS, OUT_RATE, VideoDecoder};
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Decoded video frames kept ahead of the clock.
const AHEAD: usize = 4;
/// The wait of a thread with nothing to do.
const IDLE: Duration = Duration::from_millis(10);

pub enum Sink {
    /// The sound server (PulseAudio or PipeWire).
    Pulse,
    /// No sound, at real time: for tests and for a page with no sound device.
    Silent,
}

#[derive(Default)]
struct Ctl {
    playing: bool,
    /// Changes at each seek.
    epoch: u64,
    quit: bool,
    volume: f32,
}

struct Shared {
    bufs: Vec<Arc<Mutex<SourceBuf>>>,
    ctl: Mutex<Ctl>,
    wake: Condvar,
    /// Microseconds.
    clock: AtomicI64,
    /// The display size, `width << 32 | height`. 0: the coded size.
    size: AtomicU64,
    frame: Mutex<Option<Arc<Frame>>>,
    shown: AtomicU64,
}

pub struct Player {
    s: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    video: bool,
    audio: bool,
}

/// A coded frame, with no copy of its bytes.
struct Coded {
    pts: i64,
    dts: i64,
    key: bool,
    chunk: Arc<[u8]>,
    at: Range<usize>,
}

impl Shared {
    fn find(&self, kind: Kind) -> Option<(usize, crate::mp4::Track)> {
        self.bufs.iter().enumerate().find_map(|(i, b)| Some((i, b.lock().ok()?.tracks.iter().find(|t| t.track.kind == kind)?.track.clone())))
    }

    /// The frame after decode time `after` (or the first frame), of the track `id` in buffer `b`.
    fn next(&self, b: usize, id: u32, after: Option<i64>) -> Option<Coded> {
        let buf = self.bufs[b].lock().ok()?;
        let t = buf.tracks.iter().find(|t| t.track.id == id)?;
        let i = after.map_or(0, |a| t.frames.partition_point(|f| f.dts <= a));
        let f = t.frames.get(i)?;
        Some(Coded { pts: f.pts, dts: f.dts, key: f.key, chunk: f.chunk.clone(), at: f.at.clone() })
    }

    /// The decode time just before the key frame of the group that holds `at`.
    fn start_of(&self, b: usize, id: u32, at: i64) -> Option<i64> {
        let buf = self.bufs[b].lock().ok()?;
        let t = buf.tracks.iter().find(|t| t.track.id == id)?;
        let k = t.frames.iter().filter(|f| f.key && f.pts <= at).map(|f| f.dts).max()?;
        Some(k - 1)
    }

    /// Wait while paused. `None`: quit. Gives the epoch and the volume.
    fn gate(&self, need_play: bool) -> Option<(u64, f32)> {
        let mut c = self.ctl.lock().ok()?;
        while !c.quit && need_play && !c.playing {
            c = self.wake.wait_timeout(c, IDLE * 10).ok()?.0;
        }
        (!c.quit).then_some((c.epoch, c.volume))
    }
}

impl Player {
    pub fn new(bufs: Vec<Arc<Mutex<SourceBuf>>>, sink: Sink) -> Player {
        let s = Arc::new(Shared { bufs, ctl: Mutex::new(Ctl { volume: 1.0, ..Ctl::default() }), wake: Condvar::new(), clock: AtomicI64::new(0), size: AtomicU64::new(0), frame: Mutex::new(None), shown: AtomicU64::new(0) });
        let (video, audio) = (s.find(Kind::Video), s.find(Kind::Audio));
        let mut threads = Vec::new();
        let has = (video.is_some(), audio.is_some());
        if let Some((b, t)) = audio {
            let s = s.clone();
            threads.extend(std::thread::Builder::new().name("bare-audio".into()).spawn(move || audio_loop(&s, b, t, sink)).ok());
        }
        if let Some((b, t)) = video {
            let s = s.clone();
            let clock = !has.1;
            threads.extend(std::thread::Builder::new().name("bare-video".into()).spawn(move || video_loop(&s, b, t, clock)).ok());
        }
        Player { s, threads, video: has.0, audio: has.1 }
    }

    pub fn has_video(&self) -> bool {
        self.video
    }

    pub fn has_audio(&self) -> bool {
        self.audio
    }

    /// The position, in microseconds.
    pub fn clock(&self) -> i64 {
        self.s.clock.load(Relaxed)
    }

    /// The frame to show now.
    pub fn frame(&self) -> Option<Arc<Frame>> {
        self.s.frame.lock().ok()?.clone()
    }

    /// Changes each time a new frame is shown.
    pub fn frame_count(&self) -> u64 {
        self.s.shown.load(Relaxed)
    }

    pub fn set_size(&self, w: u32, h: u32) {
        self.s.size.store(u64::from(w) << 32 | u64::from(h), Relaxed);
    }

    fn ctl(&self, f: impl FnOnce(&mut Ctl)) {
        if let Ok(mut c) = self.s.ctl.lock() {
            f(&mut c);
        }
        self.s.wake.notify_all();
    }

    pub fn play(&self) {
        self.ctl(|c| c.playing = true);
    }

    pub fn pause(&self) {
        self.ctl(|c| c.playing = false);
    }

    pub fn set_volume(&self, v: f32) {
        self.ctl(|c| c.volume = v);
    }

    pub fn seek(&self, to: i64) {
        self.s.clock.store(to, Relaxed);
        self.ctl(|c| c.epoch += 1);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.ctl(|c| c.quit = true);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn audio_loop(s: &Shared, b: usize, track: crate::mp4::Track, sink: Sink) {
    let Ok(mut dec) = AudioDecoder::new(track.codec, &track.extra) else { return };
    let mut out = match sink {
        Sink::Pulse => AudioOut::open("bare").ok(),
        Sink::Silent => None,
    };
    let us = |n: usize| (n / OUT_CHANNELS as usize) as i64 * 1_000_000 / i64::from(OUT_RATE);
    let (mut epoch, mut last, mut skip, mut end) = (u64::MAX, None, 0, None::<i64>);
    // The silent sink keeps real time: the time when its written sound ends.
    let mut due = Instant::now();
    loop {
        let Some((e, volume)) = s.gate(true) else { return };
        if e != epoch {
            epoch = e;
            skip = s.clock.load(Relaxed);
            last = s.start_of(b, track.id, skip);
            dec.reset();
            if let Some(o) = &mut out {
                o.flush();
            }
            end = None;
            due = Instant::now();
        }
        let Some(f) = s.next(b, track.id, last) else {
            // No more data: the clock runs to the end of the written sound.
            if let Some(o) = &mut out
                && let (Some(e), Ok(l)) = (end, o.latency())
            {
                s.clock.store(e - l.as_micros() as i64, Relaxed);
            } else if let Some(e) = end {
                s.clock.store(e.min(e - due.saturating_duration_since(Instant::now()).as_micros() as i64), Relaxed);
            }
            std::thread::sleep(IDLE);
            continue;
        };
        last = Some(f.dts);
        if dec.send(&f.chunk[f.at.clone()], f.pts).is_err() {
            continue;
        }
        while let Ok(Some(mut a)) = dec.receive() {
            let n = us(a.samples.len());
            if a.pts + n <= skip {
                continue;
            }
            if volume != 1.0 {
                a.samples.iter_mut().for_each(|x| *x *= volume);
            }
            match &mut out {
                Some(o) => {
                    if o.write(&a.samples).is_err() {
                        return;
                    }
                    let l = o.latency().map_or(0, |l| l.as_micros() as i64);
                    s.clock.store(a.pts + n - l, Relaxed);
                }
                None => {
                    // Hold about 50 ms in the silent sink, as a sound server does.
                    due = due.max(Instant::now()) + Duration::from_micros(n as u64);
                    if let Some(w) = due.checked_duration_since(Instant::now()).and_then(|d| d.checked_sub(Duration::from_millis(50))) {
                        std::thread::sleep(w);
                    }
                    let left = due.saturating_duration_since(Instant::now()).as_micros() as i64;
                    s.clock.store(a.pts + n - left, Relaxed);
                }
            }
            end = Some(a.pts + n);
        }
    }
}

fn video_loop(s: &Shared, b: usize, track: crate::mp4::Track, own_clock: bool) {
    let Ok(mut dec) = VideoDecoder::new(track.codec, &track.extra) else { return };
    let (mut epoch, mut last, mut skip, mut drained) = (u64::MAX, None, 0, false);
    let mut ready: VecDeque<Frame> = VecDeque::new();
    // With no audio: the clock at `base.1` was `base.0`.
    let mut base: Option<(i64, Instant)> = None;
    loop {
        let Some((e, _)) = s.gate(false) else { return };
        let playing = s.ctl.lock().is_ok_and(|c| c.playing);
        if e != epoch {
            epoch = e;
            skip = s.clock.load(Relaxed);
            last = s.start_of(b, track.id, skip);
            dec.reset();
            ready.clear();
            drained = false;
            base = None;
        }
        if own_clock {
            match (playing, base) {
                (true, None) => base = Some((s.clock.load(Relaxed), Instant::now())),
                (true, Some((at, t))) => {
                    // The clock stops at the last decoded frame when the data ends.
                    let now = at + t.elapsed().as_micros() as i64;
                    let cap = ready.back().map_or(i64::MAX, |f| f.pts + 100_000);
                    s.clock.store(now.min(cap), Relaxed);
                }
                (false, Some(_)) => base = None,
                (false, None) => {}
            }
        }
        let clock = s.clock.load(Relaxed);
        // Show the newest frame that is due.
        let mut due = None;
        while ready.front().is_some_and(|f| f.pts <= clock) {
            due = ready.pop_front();
        }
        if let Some(f) = due {
            if let Ok(mut cur) = s.frame.lock() {
                *cur = Some(Arc::new(f));
            }
            s.shown.fetch_add(1, Relaxed);
        }
        if ready.len() >= AHEAD {
            std::thread::sleep(IDLE.min(Duration::from_micros((ready[0].pts - clock).clamp(1_000, 10_000) as u64)));
            continue;
        }
        // At the end of the data the decoder gives out the frames it holds (frame threads hold some). After that it takes only a key frame.
        match s.next(b, track.id, last) {
            None if drained => {
                std::thread::sleep(IDLE);
                continue;
            }
            None => {
                dec.flush();
                drained = true;
            }
            Some(f) if drained && !f.key => {
                last = Some(f.dts);
                continue;
            }
            Some(f) => {
                drained = false;
                last = Some(f.dts);
                if dec.send(&f.chunk[f.at.clone()], f.pts).is_err() {
                    continue;
                }
            }
        }
        let size = match s.size.load(Relaxed) {
            0 => (track.width, track.height),
            v => ((v >> 32) as u32, v as u32),
        };
        while let Ok(Some(fr)) = dec.receive(size) {
            if fr.pts + 1 >= skip || ready.is_empty() && fr.pts >= skip - 1 {
                ready.push_back(fr);
            }
        }
        if drained {
            dec.reset();
        }
        ready.make_contiguous().sort_by_key(|f| f.pts);
        // A seek shows the first frame at or after the target before play starts.
        if !playing && s.frame.lock().is_ok_and(|c| c.as_ref().is_none_or(|c| c.pts < skip))
            && let Some(f) = ready.iter().position(|f| f.pts >= skip).and_then(|i| ready.remove(i))
        {
            if let Ok(mut cur) = s.frame.lock() {
                *cur = Some(Arc::new(f));
            }
            s.shown.fetch_add(1, Relaxed);
        }
    }
}
