//! Tests of the time of the animations on the live clock: it does not move within a task or a frame, and it moves between them.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const CSS: &str = "#a,#b{position:absolute;left:0;top:0;width:10px;height:10px} #a{transition:left 1s linear} #a.go{left:1000px}";
const JS: &str = "var a = document.getElementById('a'), b = document.getElementById('b');
    function x(e) { return e.getBoundingClientRect().left }
    function wait(ms) { var t = performance.now(); while (performance.now() - t < ms); }
    x(a);";

fn page() -> Browser {
    let html = format!("<!doctype html><html><head><style>{CSS}</style></head><body><div id=a></div><div id=b></div></body></html>");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 500_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    js(&mut b, JS);
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => panic!("{src}: {e:?}"),
    }
}

/// A slow script starts a transition, and an animation 40 ms later. Chrome gives both the same start.
#[test]
fn what_one_script_starts_moves_together() {
    let mut b = page();
    js(&mut b, "a.className = 'go'; x(a); wait(40); b.animate([{ left: '0px' }, { left: '1000px' }], 1000)");
    std::thread::sleep(std::time::Duration::from_millis(60));
    assert_eq!(js(&mut b, "var p = x(a), q = x(b); String(p > 50 && Math.abs(p - q) < 0.1) + (p > 50 && Math.abs(p - q) < 0.1 ? '' : ' ' + p + ' ' + q)"), "true");
}

#[test]
fn two_reads_in_one_script_give_one_value() {
    let mut b = page();
    js(&mut b, "a.className = 'go'; x(a)");
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert_eq!(js(&mut b, "var p = x(a); wait(40); String(p > 0) + (x(a) - p)"), "true0");
}

/// The end of a task lets the time go on: the next task and the next script see a later value.
#[test]
fn the_time_moves_between_tasks() {
    let mut b = page();
    js(&mut b, "var seen = []; a.className = 'go'; x(a); setTimeout(function () { seen.push(x(a)); wait(40); seen.push(x(a)) }, 20); setTimeout(function () { seen.push(x(a)) }, 25)");
    std::thread::sleep(std::time::Duration::from_millis(40));
    b.run_scheduled_tasks(100).unwrap();
    assert_eq!(js(&mut b, "String(seen.length) + (seen[0] > 0) + (seen[0] === seen[1]) + (seen[2] >= seen[0] + 30)"), "3truetruetrue");
}

/// A frame soon after a read does not sample the animations again: each sample restyles their elements.
#[test]
fn a_frame_soon_after_a_read_keeps_the_sample() {
    let mut b = page();
    js(&mut b, "a.className = 'go'; x(a)");
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let from = std::time::Instant::now();
        let p = js(&mut b, "String(x(a))");
        std::thread::sleep(std::time::Duration::from_millis(3));
        b.dom.motion_time_is(b.dom.now_ms());
        let q = js(&mut b, "String(x(a))");
        if from.elapsed().as_millis() < 12 {
            assert_eq!(p, q);
            return;
        }
    }
    panic!("the machine is too slow for this test");
}
