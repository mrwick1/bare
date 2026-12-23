//! The frames of a playing `<video>` become its picture in the document (`Browser::media_frames`), which paint draws. Fixture: 1 s of a red
//! 64x48 H.264 video and AAC in fragmented MP4. The player runs on real time with no sound.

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
fn a_playing_video_gives_its_frames_to_the_document() {
    let Some(mut b) = loaded() else { return };
    let n = {
        let doc = b.dom.doc.borrow();
        let mut stack = vec![doc.root()];
        std::iter::from_fn(|| stack.pop().inspect(|&n| stack.extend(doc.children(n)))).find(|&n| doc.attr(n, bare_html::dom::Atom::ID) == Some("v")).unwrap()
    };
    assert_eq!(b.media_frames(), (false, false));
    js(&mut b, "v.play(); 1");
    b.advance_time(10.0, 10_000).unwrap();
    pass(&mut b, 300);
    let (changed, playing) = b.media_frames();
    assert!(changed && playing);
    let (w, h, px) = b.dom.doc.borrow().image(n).cloned().expect("a picture");
    assert_eq!((w, h), (64, 48));
    // Red, as 0xAARRGGBB.
    let p = px.shared()[0];
    assert!(p >> 16 & 0xff > 200 && p >> 8 & 0xff < 60, "{p:#x}");
    assert_eq!(b.media_frames().0, false, "no new frame since the last call");
    js(&mut b, "v.pause(); 1");
    assert_eq!(b.media_frames().1, false);
}
