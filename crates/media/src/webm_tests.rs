//! The WebM parser: 1 s of a red 64x48 VP9 video (10 frames, a key frame every 5) and a 440 Hz Opus sine in 3 clusters, made by `ffmpeg -f webm
//! -cluster_time_limit 500`.

use crate::mp4::{Event, Kind};
use crate::webm::Parser;
use crate::{AudioDecoder, Codec, VideoDecoder, ffmpeg};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fixtures/media/red-sine.webm");

fn parse(b: &[u8], chunk: usize) -> Vec<Event> {
    let mut p = Parser::default();
    b.chunks(chunk).flat_map(|c| p.push(c).unwrap()).collect()
}

/// Each sample as (track, pts, dur, key, bytes), whatever the grouping into `Media`.
fn flat(ev: &[Event]) -> Vec<(u32, i64, i64, bool, Vec<u8>)> {
    ev.iter()
        .filter_map(|e| if let Event::Media(m) = e { Some(m) } else { None })
        .flat_map(|m| m.samples.iter().map(|s| (s.track, s.pts, s.dur, s.key, m.bytes[s.at.clone()].to_vec())))
        .collect()
}

#[test]
fn tracks_and_timed_samples() {
    let ev = parse(&std::fs::read(FILE).unwrap(), 1 << 20);
    let Event::Init(tracks) = &ev[0] else { panic!("no init segment first") };
    let v = tracks.iter().find(|t| t.kind == Kind::Video).unwrap();
    assert_eq!((v.codec, v.width, v.height), (Codec::Vp9, 64, 48));
    let a = tracks.iter().find(|t| t.kind == Kind::Audio).unwrap();
    assert_eq!((a.codec, a.rate, &a.extra[..8]), (Codec::Opus, 48_000, &b"OpusHead"[..]));
    let s = flat(&ev);
    let video: Vec<_> = s.iter().filter(|x| x.0 == v.id).collect();
    assert_eq!(video.len(), 10);
    assert!(video[0].3 && video[5].3 && !video[1].3);
    assert_eq!((video[1].1 - video[0].1, video[0].2), (100_000, 100_000));
    assert_eq!(s.iter().filter(|x| x.0 == a.id).count(), 51);
}

#[test]
fn small_chunks_and_unknown_sizes_give_the_same_samples() {
    let b = std::fs::read(FILE).unwrap();
    let whole = flat(&parse(&b, 1 << 20));
    assert_eq!(flat(&parse(&b, 7)), whole);
    // A live stream: the Segment and the Clusters have the unknown size (all ones). Their sizes are 8-byte vints here.
    let mut live = b.clone();
    for id in [&[0x18, 0x53, 0x80, 0x67][..], &[0x1F, 0x43, 0xB6, 0x75]] {
        let mut at = 0;
        while let Some(i) = live[at..].windows(4).position(|w| w == id) {
            let s = at + i + 4;
            if live[s] == 0x01 {
                live[s + 1..s + 8].fill(0xff);
            }
            at = s;
        }
    }
    assert_eq!(flat(&parse(&live, 7)), whole);
}

#[test]
fn samples_decode() {
    if ffmpeg().is_none() {
        return;
    }
    let ev = parse(&std::fs::read(FILE).unwrap(), 1 << 20);
    let Event::Init(tracks) = &ev[0] else { panic!() };
    let s = flat(&ev);
    for t in tracks {
        let first = s.iter().find(|x| x.0 == t.id).unwrap();
        if t.kind == Kind::Video {
            let mut d = VideoDecoder::new(t.codec, &t.extra).unwrap();
            d.send(&first.4, first.1).unwrap();
            d.flush();
            let f = d.receive((64, 48)).unwrap().expect("a frame");
            assert!(f.bgra[2] > 230 && f.bgra[1] < 20, "not red");
        } else {
            let mut d = AudioDecoder::new(t.codec, &t.extra).unwrap();
            d.send(&first.4, first.1).unwrap();
            d.flush();
            assert!(d.receive().unwrap().is_some(), "no audio");
        }
    }
}

#[test]
fn broken_input_is_an_error_not_a_panic() {
    let b = std::fs::read(FILE).unwrap();
    let mut x = 0x2545_f491_4f6c_dd1du64;
    for cut in (0..b.len()).step_by(37) {
        let mut c = b[..cut].to_vec();
        for _ in 0..8 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            if !c.is_empty() {
                let i = x as usize % c.len();
                c[i] = (x >> 32) as u8;
            }
        }
        let _ = Parser::default().push(&c);
    }
    // An element that claims 1 GiB is refused at once, not buffered.
    // The SeekHead names the Tracks id first; the Tracks element is the last match in the header.
    let mut huge = b[..b[..600].windows(4).rposition(|w| w == [0x16, 0x54, 0xAE, 0x6B]).unwrap()].to_vec();
    huge.extend([0x16, 0x54, 0xAE, 0x6B, 0x08, 0x40, 0, 0, 0, 0, 0, 0]);
    assert!(Parser::default().push(&huge).is_err());
}
