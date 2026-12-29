//! A `wait js` check sees a change of the page soon, also when the page has a timer that is far away. The check that the 100 ms rule
//! skipped was lost, so the step waited for the far timer.

mod common;

use bare_drive::run::{Options, Redactor, run};
use bare_drive::steps::parse;
use std::collections::HashMap;
use std::time::{Duration, Instant};

fn route(_: &str, _: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    (200, "text/html", b"<!DOCTYPE html><title>t</title><script>setTimeout(() => {}, 9000); addEventListener('load', () => setTimeout(() => { window.done = 1 }, 15))</script>".to_vec())
}

#[test]
fn a_far_timer_does_not_delay_the_js_check() {
    let origin = common::serve_route(route);
    let (ok, json, took) = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let vars = HashMap::from([("ORIGIN".to_string(), origin)]);
            let steps = parse("open ${ORIGIN}/\nwait js \"window.done == 1\"", &vars).unwrap();
            let opt = Options { size: (800, 600), timeout: Duration::from_secs(20), out: None, window: false, progress: false };
            let mut red = Redactor::default();
            let start = Instant::now();
            let rep = run(&steps, &opt, &mut red);
            (rep.ok, rep.json(&red), start.elapsed())
        })
        .unwrap()
        .join()
        .unwrap();
    assert!(ok, "{json}");
    assert!(took < Duration::from_secs(5), "the step took {took:?}");
}
