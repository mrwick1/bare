//! The fragmented MP4 parser: 1 s of a red 64x48 H.264 video (10 frames, a key frame every 5) and a 440 Hz AAC sine, made by `ffmpeg -movflags
//! frag_keyframe+empty_moov+default_base_moof`.

use crate::mp4::{Event, Kind, Parser};
use crate::{AudioDecoder, Codec, VideoDecoder, ffmpeg};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fixtures/media/red-sine-frag.mp4");

fn parse(chunk: usize) -> Vec<Event> {
    let b = std::fs::read(FILE).unwrap();
    let mut p = Parser::default();
    b.chunks(chunk).flat_map(|c| p.push(c).unwrap()).collect()
}

#[test]
fn init_segment_gives_the_tracks() {
    let ev = parse(1 << 20);
    let Event::Init(tracks) = &ev[0] else { panic!("no init segment first") };
    assert_eq!(tracks.len(), 2);
    let v = tracks.iter().find(|t| t.kind == Kind::Video).unwrap();
    assert_eq!((v.codec, v.width, v.height), (Codec::H264, 64, 48));
    assert_eq!(v.extra[0], 1, "avcC version");
    let a = tracks.iter().find(|t| t.kind == Kind::Audio).unwrap();
    assert_eq!((a.codec, a.rate), (Codec::Aac, 48_000));
    assert!(!a.extra.is_empty(), "AudioSpecificConfig");
}

#[test]
fn fragments_give_timed_samples() {
    let ev = parse(1 << 20);
    let Event::Init(tracks) = &ev[0] else { panic!() };
    let vid = tracks.iter().find(|t| t.kind == Kind::Video).unwrap().id;
    let media: Vec<_> = ev.iter().filter_map(|e| if let Event::Media(m) = e { Some(m) } else { None }).collect();
    assert_eq!(media.len(), 2);
    let video: Vec<_> = media.iter().flat_map(|m| m.samples.iter().filter(|s| s.track == vid)).collect();
    assert_eq!(video.len(), 10);
    assert!(video[0].key && video[5].key && !video[1].key);
    assert!(video.windows(2).all(|w| w[1].dts > w[0].dts));
    // 10 frames per second: 100 ms apart, in microseconds.
    assert_eq!(video[1].dts - video[0].dts, 100_000);
    assert_eq!(video[0].dur, 100_000);
}

#[test]
fn small_chunks_give_the_same_result() {
    assert_eq!(format!("{:?}", parse(7)), format!("{:?}", parse(1 << 20)));
}

#[test]
fn samples_decode() {
    if ffmpeg().is_none() {
        return;
    }
    let ev = parse(1 << 20);
    let Event::Init(tracks) = &ev[0] else { panic!() };
    let Event::Media(m) = &ev[1] else { panic!() };
    for t in tracks {
        let s = m.samples.iter().find(|s| s.track == t.id).unwrap();
        let data = &m.bytes[s.at.clone()];
        match t.kind {
            Kind::Video => {
                let mut d = VideoDecoder::new(t.codec, &t.extra).unwrap();
                d.send(data, s.pts).unwrap();
                d.flush();
                let f = d.receive((64, 48)).unwrap().expect("a frame");
                assert!(f.bgra[2] > 230 && f.bgra[1] < 20, "not red");
            }
            Kind::Audio => {
                let mut d = AudioDecoder::new(t.codec, &t.extra).unwrap();
                d.send(data, s.pts).unwrap();
                d.flush();
                assert!(d.receive().unwrap().is_some(), "no audio");
            }
        }
    }
}

#[test]
fn a_broken_fragment_is_an_error_not_a_panic() {
    let mut b = std::fs::read(FILE).unwrap();
    // Cut the first mdat short and change its size so that the samples point past its end.
    let moof = 28 + 1228;
    let mdat = moof + u32::from_be_bytes(b[moof..moof + 4].try_into().unwrap()) as usize;
    b.truncate(mdat + 16);
    b[mdat..mdat + 4].copy_from_slice(&16u32.to_be_bytes());
    assert!(Parser::default().push(&b).is_err());
    // Random bytes never panic.
    let mut x = 0x2545_f491_4f6c_dd1du64;
    for _ in 0..2000 {
        let mut junk = b"\0\0\0\x10moov".to_vec();
        junk.extend((0..64).map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        }));
        let _ = Parser::default().push(&junk);
    }
}
