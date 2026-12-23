//! The player: decode threads over `SourceBuf`, the clock, the current frame, pause and seek. The audio goes to a silent sink that
//! keeps real time, so the test needs no sound server. Fixture: 1 s of H.264 (presentation 200 ms to 1.2 s) and AAC in fMP4.

use crate::mime::Container;
use crate::player::{Player, Sink};
use crate::source::SourceBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fixtures/media/red-sine-frag.mp4");

fn player() -> Option<Player> {
    crate::ffmpeg()?;
    let mut sb = SourceBuf::new(Container::Mp4);
    sb.append(&std::fs::read(FILE).unwrap()).unwrap();
    Some(Player::new(vec![Arc::new(Mutex::new(sb))], Sink::Silent))
}

/// Wait up to 3 s for `f`.
fn until(f: impl Fn() -> bool) -> bool {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(3) {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn it_plays_with_a_clock_and_frames() {
    let Some(p) = player() else { return };
    assert_eq!(p.clock(), 0);
    assert!(p.has_video() && p.has_audio());
    p.play();
    assert!(until(|| p.clock() >= 600_000), "clock {}", p.clock());
    let f = p.frame().expect("a frame is shown");
    assert_eq!((f.width, f.height), (64, 48));
    assert!(f.pts <= p.clock() && f.pts >= 300_000, "frame {} clock {}", f.pts, p.clock());
    // Red: B, G, R, A.
    assert!(f.bgra[2] > 200 && f.bgra[1] < 60, "{:?}", &f.bgra[..4]);
}

#[test]
fn pause_stops_the_clock() {
    let Some(p) = player() else { return };
    p.play();
    assert!(until(|| p.clock() >= 300_000));
    p.pause();
    std::thread::sleep(Duration::from_millis(60));
    let c = p.clock();
    std::thread::sleep(Duration::from_millis(150));
    assert!(p.clock() - c < 20_000, "{} then {}", c, p.clock());
}

#[test]
fn seek_moves_the_clock_and_the_frame() {
    let Some(p) = player() else { return };
    p.seek(700_000);
    assert_eq!(p.clock(), 700_000);
    assert!(until(|| p.frame().is_some_and(|f| f.pts >= 700_000)), "{:?}", p.frame().map(|f| f.pts));
    p.play();
    assert!(until(|| p.clock() >= 900_000));
}

#[test]
fn the_clock_stops_at_the_end_of_the_data() {
    let Some(p) = player() else { return };
    p.play();
    assert!(until(|| p.clock() >= 1_000_000));
    std::thread::sleep(Duration::from_millis(500));
    assert!(p.clock() <= 1_250_000, "{}", p.clock());
}
