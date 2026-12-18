//! Tests of `browser_perf_observer`: `PerformanceObserver` with the `layout-shift` and `largest-contentful-paint` entries.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::browser_ui::Pointer;
use crate::emulation::Emulation;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn page(body: &str, vitals: bool) -> Browser {
    let html = format!("<!doctype html><html style='overflow:hidden'><body style='margin:0'>{body}</body></html>");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b.set_viewport(400.0, 300.0).unwrap();
    if vitals {
        b.set_emulation(Some(&Emulation { vitals: true, ..Default::default() })).unwrap();
    }
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => format!("{e:?}"),
    }
}

const SHIFTS: &str = "var out = []; new PerformanceObserver(function (l) { l.getEntries().forEach(function (e) { var s = e.sources[0]; out.push(e.entryType + ':' + e.value.toFixed(4) + ':' + e.hadRecentInput + ':' + e.sources.length + ':' + s.node.id + ':' + s.previousRect.y + ':' + s.currentRect.y) }) })";
const PUSH: &str = "var d = document.createElement('div'); d.style.height = '50px'; document.body.insertBefore(d, document.body.firstChild)";

#[test]
fn the_entry_types_are_listed() {
    let mut b = page("", false);
    assert_eq!(js(&mut b, "PerformanceObserver.supportedEntryTypes.join()"), "largest-contentful-paint,layout-shift");
    assert_eq!(js(&mut b, "typeof LayoutShift + typeof LargestContentfulPaint + typeof PerformanceObserverEntryList"), "functionfunctionfunction");
}

#[test]
fn a_page_that_does_not_observe_queues_no_frame() {
    let mut b = page("<div id=b style='height:100px'>text</div>", false);
    js(&mut b, "PerformanceObserver.supportedEntryTypes; new PerformanceObserver(function () {}).observe({ type: 'navigation' })");
    let p = b.advance_time(500.0, 10_000).unwrap();
    assert_eq!((p.ran, p.next_due), (0, None));
}

#[test]
fn a_block_pushed_down_is_a_layout_shift() {
    // Layout Instability: impact (0..150 of 300 rows, full width) 0.5, distance 50 / 400 = 0.125, score 0.0625.
    let mut b = page("<div id=b style='height:100px;background:#ccc'></div>", true);
    b.advance_time(100.0, 10_000).unwrap();
    js(&mut b, PUSH);
    b.advance_time(100.0, 10_000).unwrap();
    js(&mut b, &format!("{SHIFTS}.observe({{ type: 'layout-shift', buffered: true }})"));
    b.advance_time(100.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "out.join()"), "layout-shift:0.0625:false:1:b:0:50");
}

#[test]
fn without_vitals_tracking_starts_at_observe() {
    let mut b = page("<div id=b style='height:100px;background:#ccc'></div>", false);
    b.advance_time(100.0, 10_000).unwrap();
    js(&mut b, PUSH);
    b.advance_time(100.0, 10_000).unwrap();
    js(&mut b, &format!("{SHIFTS}.observe({{ type: 'layout-shift', buffered: true }})"));
    b.advance_time(100.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "out.length"), "0");
    js(&mut b, PUSH);
    b.advance_time(100.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "out.join()"), "layout-shift:0.0625:false:1:b:50:100");
}

#[test]
fn a_shift_soon_after_input_has_recent_input() {
    let mut b = page("<div id=b style='height:100px;background:#ccc'></div>", true);
    js(&mut b, &format!("{SHIFTS}.observe({{ type: 'layout-shift' }})"));
    b.advance_time(100.0, 10_000).unwrap();
    b.ui_pointer_button(None, Pointer::default(), 0, true, None).unwrap();
    js(&mut b, PUSH);
    b.advance_time(600.0, 10_000).unwrap();
    js(&mut b, PUSH);
    b.advance_time(100.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "out.map(function (s) { return s.split(':')[2] }).join()"), "true,false");
}

#[test]
fn disconnect_stops_the_entries() {
    let mut b = page("<div id=b style='height:100px;background:#ccc'></div>", false);
    js(&mut b, &format!("{SHIFTS}; var o = new PerformanceObserver(function () {{ out.push('x') }}); o.observe({{ type: 'layout-shift' }})"));
    b.advance_time(100.0, 10_000).unwrap();
    js(&mut b, &format!("o.disconnect(); {PUSH}"));
    b.advance_time(100.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "out.length"), "0");
}

#[test]
fn an_observer_survives_collection() {
    let mut b = page("<div id=b style='height:100px;background:#ccc'></div>", false);
    js(&mut b, "var out = []; (function () { new PerformanceObserver(function (l) { out.push(l.getEntries().length) }).observe({ type: 'layout-shift' }) })()");
    b.advance_time(100.0, 10_000).unwrap();
    b.collect(&[]).unwrap();
    js(&mut b, PUSH);
    b.advance_time(100.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "out.join()"), "1");
}

#[test]
fn a_larger_text_block_is_a_new_contentful_paint() {
    let mut b = page("<p id=s style='margin:0;font-size:10px'>hi</p>", true);
    b.advance_time(100.0, 10_000).unwrap();
    js(&mut b, "var h = document.createElement('h1'); h.id = 'h'; h.style.cssText = 'margin:0;font-size:40px'; h.textContent = 'A big heading'; document.body.appendChild(h)");
    b.advance_time(100.0, 10_000).unwrap();
    // After input, a larger block is not a candidate.
    b.ui_pointer_button(None, Pointer::default(), 0, true, None).unwrap();
    js(&mut b, "var g = document.createElement('div'); g.style.cssText = 'font-size:80px'; g.textContent = 'Even bigger text'; document.body.appendChild(g)");
    b.advance_time(100.0, 10_000).unwrap();
    js(&mut b, "var out = []; new PerformanceObserver(function (l) { l.getEntries().forEach(function (e) { out.push(e.entryType + ':' + e.id + ':' + (e.size > 0 && Number.isInteger(e.size)) + ':' + (e.element && e.element.id) + ':' + (e.startTime === e.renderTime)) }) }).observe({ type: 'largest-contentful-paint', buffered: true })");
    b.advance_time(100.0, 10_000).unwrap();
    assert_eq!(js(&mut b, "out.join()"), "largest-contentful-paint:s:true:s:true,largest-contentful-paint:h:true:h:true");
}

/// The layout shift of `body` after `PUSH`, as `value:source@x,y,w,h>y` (headless Chrome 155 gave the same values).
fn shift_of(body: &str) -> String {
    let mut b = page(body, true);
    b.advance_time(100.0, 10_000).unwrap();
    js(&mut b, PUSH);
    b.advance_time(100.0, 10_000).unwrap();
    js(&mut b, "var out = []; new PerformanceObserver(function (l) { l.getEntries().forEach(function (e) { out.push(e.value + ':' + e.sources.map(function (s) { var p = s.previousRect; return s.node.id + '@' + [p.x, p.y, p.width, p.height] + '>' + s.currentRect.y }).join('|')) }) }).observe({ type: 'layout-shift', buffered: true })");
    b.advance_time(100.0, 10_000).unwrap();
    js(&mut b, "out.join()")
}

#[test]
fn shifts_match_chrome() {
    // An empty box with no background paints nothing: no shift.
    assert_eq!(shift_of("<div id=b style='height:100px'></div>"), "");
    // Text counts with its block.
    assert_eq!(shift_of("<div id=b style='height:100px'>hello</div>"), "0.0625:b@0,0,400,100>50");
    // Half the width: impact 0.25.
    assert_eq!(shift_of("<div id=b style='height:100px;width:200px;background:#ccc'></div>"), "0.03125:b@0,0,200,100>50");
    // A wrapper holds the box that paints: the source is the wrapper.
    assert_eq!(shift_of("<div id=w><div id=c style='height:100px;background:#ccc'></div></div>"), "0.0625:w@0,0,400,100>50");
}
