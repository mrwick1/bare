//! WebM blocks with no duration (no `DefaultDuration` and no `BlockDuration`, as YouTube's Opus streams have): each takes the time to the next
//! block of its track, and the last one the duration before it. Fixture: `red-sine.webm` (10 VP9 frames of 100 ms, 20 ms Opus frames) with its
//! `DefaultDuration` elements renamed to an unknown element.

use crate::mp4::{Event, Kind};
use crate::webm::Parser;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fixtures/media/red-sine.webm");

fn durations(chunk: usize, kind: Kind) -> Vec<i64> {
    let mut b = std::fs::read(FILE).unwrap();
    let mut n = 0;
    for i in 0..b.len() - 2 {
        if b[i..i + 3] == [0x23, 0xE3, 0x83] {
            b[i + 2] = 0x84;
            n += 1;
        }
    }
    assert!(n > 0, "the fixture has a DefaultDuration");
    let mut p = Parser::default();
    let ev: Vec<Event> = b.chunks(chunk).flat_map(|c| p.push(c).unwrap()).collect();
    let Event::Init(tracks) = &ev[0] else { panic!("no init segment first") };
    let a = tracks.iter().find(|t| t.kind == kind).unwrap().id;
    ev.iter().filter_map(|e| if let Event::Media(m) = e { Some(m) } else { None }).flat_map(|m| m.samples.iter().filter(|s| s.track == a).map(|s| s.dur)).collect()
}

#[test]
fn blocks_with_no_duration_take_the_time_to_the_next_block() {
    let d = durations(1 << 20, Kind::Audio);
    assert_eq!(d.len(), 51);
    // The first block starts 1 ms early (the encoder delay). The last block is a `BlockGroup` with its own duration.
    assert!(d[0] == 21_000 && d[1..50].iter().all(|&x| x == 20_000) && d[50] == 7_000, "{d:?}");
    let v = durations(1 << 20, Kind::Video);
    assert!(v.len() == 10 && v.iter().all(|&x| x == 100_000), "{v:?}");
}

#[test]
fn the_duration_holds_across_pushes() {
    // A push of one block has no next block: it takes the time since the block before it. The first block of the stream has none.
    let d = durations(97, Kind::Audio);
    assert!(d[0] == 0 && d[1] == 21_000 && d[2..50].iter().all(|&x| x == 20_000), "{d:?}");
}
