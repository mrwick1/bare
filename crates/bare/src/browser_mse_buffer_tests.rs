//! `SourceBuffer` (Media Source Extensions): `addSourceBuffer`, `appendBuffer`, `buffered`, `remove`, `abort`, `timestampOffset` and the
//! events. Fixture: 1 s of H.264 (presentation times 200 ms to 1.2 s) and AAC in fragmented MP4.

use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fixtures/media/red-sine-frag.mp4");
const TYPE: &str = "video/mp4; codecs=\"avc1.64000a, mp4a.40.2\"";

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

/// A page with an open `MediaSource` `ms`, the fixture bytes in `media`, and `log`. `None` with no FFmpeg 9.
fn open() -> Option<Browser> {
    bare_media::ffmpeg()?;
    let mut b = Browser::new(tree::parse("<!doctype html><html><body><video id=v></video></body></html>"), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    let bytes: Vec<String> = std::fs::read(FILE).unwrap().iter().map(u8::to_string).collect();
    js(&mut b, &format!("var media = new Uint8Array([{}]); var log = []; var ms = new MediaSource(); document.getElementById('v').src = URL.createObjectURL(ms); 1", bytes.join(",")));
    b.advance_time(400.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "ms.readyState"), "open");
    Some(b)
}

fn add(b: &mut Browser) {
    js(b, &format!("var sb = ms.addSourceBuffer('{}'); ['updatestart', 'update', 'updateend', 'error', 'abort'].forEach(function (t) {{ sb.addEventListener(t, function () {{ log.push(t) }}) }}); 1", TYPE.replace('"', "\\\"")));
}

fn ranges(b: &mut Browser) -> String {
    js(b, "var r = sb.buffered, o = []; for (var i = 0; i < r.length; i++) o.push(r.start(i).toFixed(3) + '-' + r.end(i).toFixed(3)); o.join()")
}

#[test]
fn add_source_buffer_checks_the_state_and_the_type() {
    let Some(mut b) = open() else { return };
    assert_eq!(js(&mut b, "try { ms.addSourceBuffer('') } catch (e) { e.name }"), "TypeError");
    assert_eq!(js(&mut b, "try { ms.addSourceBuffer('video/x-flv') } catch (e) { e.name }"), "NotSupportedError");
    assert_eq!(js(&mut b, "try { new MediaSource().addSourceBuffer('video/webm; codecs=\"vp9\"') } catch (e) { e.name }"), "InvalidStateError");
    add(&mut b);
    assert_eq!(js(&mut b, "[sb instanceof SourceBuffer, sb instanceof EventTarget, sb.mode, sb.updating, sb.buffered.length, sb.timestampOffset, sb.appendWindowStart, sb.appendWindowEnd].join()"), "true,true,segments,false,0,0,0,Infinity");
}

#[test]
fn append_buffer_fills_buffered() {
    let Some(mut b) = open() else { return };
    add(&mut b);
    assert_eq!(js(&mut b, "sb.appendBuffer(media); var u = sb.updating; try { sb.appendBuffer(media) } catch (e) { log.push(e.name) } u"), "true");
    b.advance_time(400.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "log.join()"), "InvalidStateError,updatestart,update,updateend");
    assert_eq!(js(&mut b, "sb.updating"), "false");
    let r = ranges(&mut b);
    assert!(r.starts_with("0.200-1.") && !r.contains(','), "{r}");
}

#[test]
fn remove_and_timestamp_offset() {
    let Some(mut b) = open() else { return };
    add(&mut b);
    js(&mut b, "sb.appendBuffer(media); 1");
    b.advance_time(400.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "try { sb.remove(0.7, Infinity) } catch (e) { e.name }"), "TypeError", "no duration yet");
    js(&mut b, "log = []; ms.duration = 2; sb.remove(0.7, Infinity); 1");
    b.advance_time(400.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "log.join()"), "updatestart,update,updateend");
    assert_eq!(ranges(&mut b), "0.200-0.700");
    js(&mut b, "sb.timestampOffset = 10; sb.appendBuffer(media); 1");
    b.advance_time(400.0, 10_000).unwrap();
    assert!(ranges(&mut b).starts_with("0.200-0.700,10.200-11."), "{}", ranges(&mut b));
}

#[test]
fn a_bad_segment_ends_the_stream_with_an_error() {
    let Some(mut b) = open() else { return };
    add(&mut b);
    js(&mut b, "ms.onsourceended = function () { log.push('ended') }; sb.appendBuffer(new Uint8Array([0, 0, 0, 3, 102, 116, 121, 112])); 1");
    b.advance_time(400.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "log.join() + ':' + ms.readyState"), "updatestart,error,updateend,ended:ended");
}

#[test]
fn abort_stops_an_append() {
    let Some(mut b) = open() else { return };
    add(&mut b);
    js(&mut b, "sb.appendBuffer(media); sb.abort(); log.push(sb.updating); 1");
    b.advance_time(400.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "log.join()"), "false,abort,updateend");
    assert_eq!(js(&mut b, "sb.buffered.length"), "0");
}
