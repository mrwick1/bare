//! The SourceBuffer model: coded frame processing over the parsers. Fixture: 1 s of a red 64x48 H.264 video (10 frames of 100 ms, a key
//! frame every 5, B-frames: presentation times 200 ms to 1.1 s) and an AAC sine, in fragmented MP4.

use crate::mime::Container;
use crate::mp4::Kind;
use crate::source::SourceBuf;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fixtures/media/red-sine-frag.mp4");

fn loaded() -> SourceBuf {
    let mut sb = SourceBuf::new(Container::Mp4);
    let init = sb.append(&std::fs::read(FILE).unwrap()).unwrap();
    assert_eq!(init.map(|t| t.len()), Some(2), "the init segment gives 2 tracks");
    sb
}

fn video(sb: &SourceBuf) -> Vec<(i64, bool)> {
    let t = sb.tracks.iter().find(|t| t.track.kind == Kind::Video).unwrap();
    t.frames.iter().map(|f| (f.pts, f.key)).collect()
}

#[test]
fn an_append_buffers_both_tracks() {
    let sb = loaded();
    assert_eq!(video(&sb).len(), 10);
    let r = sb.buffered();
    assert_eq!(r.len(), 1, "{r:?}");
    assert_eq!(r[0].0, 200_000);
    assert!((1_000_000..=1_200_000).contains(&r[0].1), "{r:?}");
    assert!(sb.bytes() > 0);
}

#[test]
fn chunks_and_a_second_append_give_the_same_frames() {
    let b = std::fs::read(FILE).unwrap();
    let mut sb = SourceBuf::new(Container::Mp4);
    for c in b.chunks(500) {
        sb.append(c).unwrap();
    }
    let once = video(&sb);
    assert_eq!(once.len(), 10);
    // The same media again replaces the frames, it does not add them.
    sb.append(&b).unwrap();
    assert_eq!(video(&sb), once);
}

#[test]
fn timestamp_offset_moves_the_frames() {
    let mut sb = SourceBuf::new(Container::Mp4);
    sb.offset = 10_000_000;
    sb.append(&std::fs::read(FILE).unwrap()).unwrap();
    assert_eq!(video(&sb)[0].0, 10_200_000);
    assert_eq!(sb.buffered()[0].0, 10_200_000);
}

#[test]
fn the_append_window_drops_frames() {
    let mut sb = SourceBuf::new(Container::Mp4);
    // The key frame at 700 ms ends past the window, so the second group goes.
    sb.window = (0, 700_000);
    sb.append(&std::fs::read(FILE).unwrap()).unwrap();
    assert_eq!(video(&sb).len(), 5);
}

#[test]
fn remove_takes_the_frames_and_their_dependents() {
    let mut sb = loaded();
    sb.remove(700_000, i64::MAX);
    assert_eq!(video(&sb).len(), 5);
    assert_eq!(sb.buffered(), vec![(200_000, 700_000)]);
    let mut sb = loaded();
    // The key frame at 200 ms goes, and the 4 frames after it in decode order depend on it.
    sb.remove(0, 300_000);
    let v = video(&sb);
    assert_eq!(v.len(), 5);
    assert_eq!(v[0], (700_000, true));
}

#[test]
fn evict_frees_the_oldest_frames_before_the_play_position() {
    let mut sb = loaded();
    let before = sb.bytes();
    assert!(sb.evict(800_000, 1));
    assert!(sb.bytes() < before);
    // The group that holds the play position stays: its key frame is at 700 ms.
    assert_eq!(video(&sb)[0].0, 700_000);
}

#[test]
fn bad_bytes_are_an_error() {
    let mut sb = SourceBuf::new(Container::Mp4);
    assert!(sb.append(&[0, 0, 0, 3, b'f', b't', b'y', b'p']).is_err());
}

#[test]
fn webm_buffers_too() {
    let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fixtures/media/red-sine.webm")).unwrap();
    let mut sb = SourceBuf::new(Container::Webm);
    assert_eq!(sb.append(&b).unwrap().map(|t| t.len()), Some(2));
    let r = sb.buffered();
    assert_eq!(r.len(), 1, "{r:?}");
    assert!(r[0].1 - r[0].0 >= 900_000, "{r:?}");
}
