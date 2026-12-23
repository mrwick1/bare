//! PulseAudio capture and playback: a very quiet tone on the default sink, recorded from its monitor. The test passes without
//! a check when there is no `libpulse` or no sound server.

use bare_rtc::audio::{Audio, Wake};
use bare_rtc::ring::Ring;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// A wake call that counts and unparks the test thread.
fn waker(count: &Arc<AtomicUsize>) -> Wake {
    let (count, test) = (count.clone(), std::thread::current());
    Arc::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
        test.unpark();
    })
}

#[test]
fn a_tone_plays_and_the_monitor_records() {
    let audio = match Audio::open("bare-rtc test") {
        Ok(audio) => audio,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    let (play_tx, play_rx) = Ring::new(4096);
    let (cap_tx, cap_rx) = Ring::new(32_768);
    let (play_wakes, cap_wakes) = (Arc::default(), Arc::default());

    let capture = audio
        .capture(Some("@DEFAULT_MONITOR@"), cap_tx, waker(&cap_wakes))
        .unwrap();
    let playback = audio.playback(None, play_rx, waker(&play_wakes)).unwrap();

    // 1 kHz at amplitude 100 (about -50 dBFS), 400 ms.
    let tone: Vec<i16> = (0..19_200)
        .map(|i| (100.0 * (std::f64::consts::TAU * 1000.0 * f64::from(i) / 48_000.0).sin()) as i16)
        .collect();
    let (start, mut sent, mut recorded, mut block) = (Instant::now(), 0, Vec::new(), [0i16; 960]);
    while start.elapsed() < Duration::from_millis(400) {
        sent += play_tx.push(&tone[sent..]);
        loop {
            let n = cap_rx.pop(&mut block);
            if n == 0 {
                break;
            }
            recorded.extend_from_slice(&block[..n]);
        }
        std::thread::park_timeout(Duration::from_millis(50));
    }

    // The streams keep the connection alive after `audio` goes.
    drop(audio);
    capture.cork(true);
    playback.cork(true);
    drop(playback);
    drop(capture);
    loop {
        let n = cap_rx.pop(&mut block);
        if n == 0 {
            break;
        }
        recorded.extend_from_slice(&block[..n]);
    }

    let level = (recorded
        .iter()
        .map(|&s| f64::from(s) * f64::from(s))
        .sum::<f64>()
        / recorded.len().max(1) as f64)
        .sqrt();
    let peak = recorded.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    let (play_wakes, cap_wakes) = (
        play_wakes.load(Ordering::Relaxed),
        cap_wakes.load(Ordering::Relaxed),
    );
    println!(
        "sent {sent} samples, recorded {} samples, wakes: playback {play_wakes}, capture {cap_wakes}, level RMS {level:.1}, peak {peak}",
        recorded.len()
    );
    assert!(
        recorded.len() >= 14_400,
        "recorded {} samples",
        recorded.len()
    );
    assert!(
        play_wakes > 0 && cap_wakes > 0,
        "wakes: playback {play_wakes}, capture {cap_wakes}"
    );
}
