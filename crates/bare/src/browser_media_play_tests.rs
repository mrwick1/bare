//! A media element that plays a `MediaSource`: `readyState`, the load events, `duration`, `videoWidth`, `buffered`, `play()`, `currentTime`,
//! `timeupdate`, `pause()` and `ended`. Fixture: 1 s of H.264 (presentation times 200 ms to 1.2 s) and AAC in fragmented MP4. The player runs
//! on real time with no sound.

use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;
use std::time::Duration;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fixtures/media/red-sine-frag.mp4");

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

/// Real time and page time pass together for `ms`.
fn pass(b: &mut Browser, ms: u64) {
    for _ in 0..ms / 25 {
        std::thread::sleep(Duration::from_millis(25));
        b.advance_time(25.0, 10_000).unwrap();
    }
}

/// A video with the fixture appended and `log` of its events. `None` with no FFmpeg 9.
fn loaded() -> Option<Browser> {
    bare_media::ffmpeg()?;
    let mut b = Browser::new(tree::parse("<!doctype html><html><body><video id=v></video></body></html>"), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    let bytes: Vec<String> = std::fs::read(FILE).unwrap().iter().map(u8::to_string).collect();
    js(&mut b, &format!("var media = new Uint8Array([{}]); var log = []; var v = document.getElementById('v'); var ms = new MediaSource(); v.src = URL.createObjectURL(ms);
        ['durationchange', 'loadedmetadata', 'loadeddata', 'canplay', 'canplaythrough', 'play', 'playing', 'waiting', 'pause', 'ended'].forEach(function (t) {{ v.addEventListener(t, function () {{ log.push(t) }}) }});
        ms.addEventListener('sourceopen', function () {{ ms.duration = 1.2; var sb = ms.addSourceBuffer('video/mp4; codecs=\"avc1.64000a, mp4a.40.2\"'); sb.appendBuffer(media) }}); 1", bytes.join(",")));
    assert_eq!(js(&mut b, "[v.readyState, isNaN(v.duration)].join()"), "0,true");
    b.advance_time(400.0, 10_000).unwrap();
    Some(b)
}

#[test]
fn appended_media_makes_the_element_ready() {
    let Some(mut b) = loaded() else { return };
    assert_eq!(js(&mut b, "log.join()"), "durationchange,loadedmetadata,loadeddata,canplay,canplaythrough");
    assert_eq!(js(&mut b, "[v.readyState, v.duration, v.videoWidth, v.videoHeight, v.paused, v.currentTime].join()"), "4,1.2,64,48,true,0");
    assert_eq!(js(&mut b, "var r = v.buffered; [r.length, r.end(0) > 0.9].join()"), "1,true");
}

#[test]
fn play_moves_the_time_and_pause_stops_it() {
    let Some(mut b) = loaded() else { return };
    js(&mut b, "log = []; var done = ''; var t = 0; v.addEventListener('timeupdate', function () { t++ }); v.play().then(function () { done = 'resolved' }); 1");
    b.advance_time(10.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "[log.join(), done, v.paused].join()"), "play,playing,resolved,false");
    pass(&mut b, 600);
    assert_eq!(js(&mut b, "[v.currentTime > 0.3, t > 0].join()"), "true,true");
    js(&mut b, "v.pause(); 1");
    b.advance_time(10.0, 10_000).unwrap();
    let a = js(&mut b, "v.currentTime");
    pass(&mut b, 200);
    assert_eq!(js(&mut b, "v.currentTime"), a);
    assert_eq!(js(&mut b, "[v.paused, log.join()].join()"), "true,play,playing,pause");
}

#[test]
fn the_end_of_the_stream_ends_the_playback() {
    let Some(mut b) = loaded() else { return };
    js(&mut b, "ms.endOfStream(); log = []; v.play(); 1");
    pass(&mut b, 1800);
    assert_eq!(js(&mut b, "[v.ended, v.paused, log.join()].join()"), "true,true,play,playing,pause,ended");
}
