//! A `wait js` check sees a change of the page soon, also when the page has a timer that is far away. The check that the 100 ms rule
//! skipped was lost, so the step waited for the far timer. And a page that is ready after a few milliseconds does not wait for 100 ms.

mod common;

use bare_drive::run::{Options, Redactor, run};
use bare_drive::steps::parse;
use std::collections::HashMap;
use std::time::{Duration, Instant};

fn route(_: &str, _: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    (200, "text/html", b"<!DOCTYPE html><title>t</title><script>setTimeout(() => {}, 9000); addEventListener('load', () => setTimeout(() => { window.done = 1; window.at = performance.now() }, 15))</script>".to_vec())
}

fn drive(script: &'static str) -> (bool, String, Duration) {
    let origin = common::serve_route(route);
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let vars = HashMap::from([("ORIGIN".to_string(), origin)]);
            let steps = parse(script, &vars).unwrap();
            let opt = Options { size: (800, 600), timeout: Duration::from_secs(20), out: None, window: false, progress: false };
            let mut red = Redactor::default();
            let start = Instant::now();
            let rep = run(&steps, &opt, &mut red);
            (rep.ok, rep.json(&red), start.elapsed())
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn a_far_timer_does_not_delay_the_js_check() {
    let (ok, json, took) = drive("open ${ORIGIN}/\nwait js \"window.done == 1\"");
    assert!(ok, "{json}");
    assert!(took < Duration::from_secs(5), "the step took {took:?}");
}

#[test]
fn a_page_that_is_ready_soon_is_seen_soon() {
    // The time between the change and the check that saw it.
    let (ok, json, _) = drive("open ${ORIGIN}/\nwait js \"window.done && (window.late ??= performance.now() - window.at, true)\"\nexpect js \"window.late < 50\"");
    assert!(ok, "{json}");
}

#[test]
fn the_same_check_in_the_next_step_runs_at_once() {
    let (ok, json, _) = drive("open ${ORIGIN}/\nwait js \"window.done == 1\"\nexpect js \"(window.done = 0, setTimeout(() => { window.done = 1; window.at = performance.now() }, 5), true)\"\nwait js \"window.done == 1\"\nexpect js \"performance.now() - window.at < 50\"");
    assert!(ok, "{json}");
}
