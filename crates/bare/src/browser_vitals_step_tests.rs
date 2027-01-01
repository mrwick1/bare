//! Tests of the step of `browser_perf_observer`: scrolled pages, boxes that do not move with the page, nodes that leave and come back.

use crate::browser::*;
use crate::emulation::Emulation;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const LOG: &str = "var out = []; new PerformanceObserver(function (l) { l.getEntries().forEach(function (e) {
    out.push(e.entryType == 'layout-shift' ? 'move ' + e.value.toFixed(4) + e.sources.map(function (s) { return ' ' + s.node.id + ' ' + s.previousRect.y + '>' + s.currentRect.y }).join()
        : 'paint ' + e.element.id + ' ' + e.size) }) })";

fn page(body: &str) -> Browser {
    let html = format!("<!doctype html><html><body style='margin:0;font:20px/20px Ahem,monospace'>{body}</body></html>");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b.set_viewport(400.0, 300.0).unwrap();
    b.set_emulation(Some(&Emulation { vitals: true, ..Default::default() })).unwrap();
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    let out = match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => format!("{e:?}"),
    };
    b.advance_time(100.0, 10_000).unwrap();
    out
}

/// The entries of `kind` after the scripts.
fn log(body: &str, kind: &str, scripts: &[&str]) -> String {
    let mut b = page(body);
    b.advance_time(100.0, 10_000).unwrap();
    for s in scripts {
        js(&mut b, s);
    }
    js(&mut b, &format!("{LOG}.observe({{ type: '{kind}', buffered: true }})"));
    js(&mut b, "out.join('|')")
}

#[test]
fn a_move_is_seen_in_a_scrolled_page_and_a_scrolled_box() {
    let body = "<div style='height:200px'></div><div id=s style='height:200px;overflow:scroll'><div id=p style='height:100px'></div><div id=b style='height:50px;background:red'></div><div style='height:500px'></div></div><div style='height:900px'></div>";
    let grow = "document.getElementById('p').style.height = '150px'";
    assert_eq!(log(body, "layout-shift", &["scrollTo(0, 100); document.getElementById('s').scrollTop = 60", grow]), "move 0.0416 b 140>190");
}

#[test]
fn a_fixed_box_and_what_it_holds_do_not_move_with_the_page() {
    let body = "<div style='position:fixed;top:20px;left:0;width:400px'><div id=p></div><div id=b>XX</div></div><div style='height:900px'></div>";
    assert_eq!(log(body, "layout-shift", &["scrollTo(0, 100)", "document.getElementById('p').style.height = '40px'"]), "move 0.0139 b 20>60");
}

#[test]
fn a_box_that_was_away_for_a_step_did_not_move() {
    let body = "<div id=p></div><div id=b style='height:50px;background:red'></div>";
    let hide = "document.getElementById('b').style.display = 'none'";
    let show = "document.getElementById('b').style.display = ''; document.getElementById('p').style.height = '60px'";
    assert_eq!(log(body, "layout-shift", &[hide, show]), "");
}

#[test]
fn a_text_that_a_scroll_shows_is_a_new_contentful_paint_once() {
    let body = "<p id=a style='margin:0'>XX</p><div style='height:600px'></div><p id=c style='margin:0'>XXXX <i>XX</i></p><div style='height:600px'></div>";
    let got = log(body, "largest-contentful-paint", &["scrollTo(0, 500)", "scrollTo(0, 0)", "scrollTo(0, 500)"]);
    let ids: Vec<&str> = got.split('|').map(|e| e.split(' ').nth(1).unwrap()).collect();
    assert_eq!(ids, ["a", "c"], "{got}");
}
