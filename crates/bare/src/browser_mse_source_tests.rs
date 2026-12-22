//! `MediaSource` (Media Source Extensions): the object, `isTypeSupported`, the object URL and the attachment to a media element.

use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn browser() -> Browser {
    let mut b = Browser::new(tree::parse("<!doctype html><html><body><video id=v></video></body></html>"), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

#[test]
fn a_new_media_source_is_closed() {
    let mut b = browser();
    let r = js(&mut b, "var ms = new MediaSource(); [typeof MediaSource, ms.readyState, ms.duration, ms instanceof EventTarget, String(ms), ms.onsourceopen].join()");
    assert_eq!(r, "function,closed,NaN,true,[object MediaSource],");
    assert_eq!(js(&mut b, "try { MediaSource() } catch (e) { e.name }"), "TypeError");
}

#[test]
fn is_type_supported_follows_the_decoders() {
    let mut b = browser();
    let have = bare_media::ffmpeg().is_some();
    let r = js(&mut b, "[MediaSource.isTypeSupported('video/webm; codecs=\"vp9\"'), MediaSource.isTypeSupported('audio/mp4; codecs=\"mp4a.40.2\"'), MediaSource.isTypeSupported('video/x-flv'), MediaSource.isTypeSupported('')].join()");
    assert_eq!(r, format!("{have},{have},false,false"));
}

#[test]
fn attaching_opens_the_source() {
    let mut b = browser();
    js(&mut b, "var log = []; var ms = new MediaSource(); ms.addEventListener('sourceopen', function (e) { log.push(e.type + ':' + ms.readyState + ':' + e.isTrusted) }); \
        var url = URL.createObjectURL(ms); var v = document.getElementById('v'); v.src = url; log.push(url.slice(0, 5) + ms.readyState); 1");
    b.advance_time(400.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "log.join()"), "blob:closed,sourceopen:open:true");
    // The element is loading, not failed.
    assert_eq!(js(&mut b, "[v.error, v.networkState, v.readyState].join()"), ",2,0");
}

#[test]
fn duration_and_end_of_stream() {
    let mut b = browser();
    js(&mut b, "var log = []; var ms = new MediaSource(); ms.onsourceended = function () { log.push('ended:' + ms.readyState) }; \
        try { ms.duration = 5 } catch (e) { log.push(e.name) } document.getElementById('v').src = URL.createObjectURL(ms); 1");
    b.advance_time(400.0, 10_000).unwrap();
    js(&mut b, "ms.duration = 12.5; log.push(ms.duration); try { ms.duration = -1 } catch (e) { log.push(e.name) } ms.endOfStream(); 1");
    b.advance_time(400.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "log.join()"), "InvalidStateError,12.5,TypeError,ended:ended");
}

#[test]
fn a_new_load_closes_the_source() {
    let mut b = browser();
    js(&mut b, "var log = []; var ms = new MediaSource(); ms.onsourceclose = function () { log.push('close:' + ms.readyState + ':' + ms.duration) }; \
        var v = document.getElementById('v'); v.src = URL.createObjectURL(ms); 1");
    b.advance_time(400.0, 10_000).unwrap();
    js(&mut b, "ms.duration = 3; v.removeAttribute('src'); v.load(); 1");
    b.advance_time(400.0, 10_000).unwrap();
    // The URL of a Blob still fails.
    assert_eq!(js(&mut b, "log.join()"), "close:closed:NaN");
    js(&mut b, "var w = document.createElement('video'); w.onerror = function () { log.push('blob-error') }; w.src = URL.createObjectURL(new Blob(['x'])); 1");
    b.advance_time(400.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "log.join()"), "close:closed:NaN,blob-error");
}
