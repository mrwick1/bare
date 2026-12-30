//! The runs of an `expect js` check get further apart, up to 100 ms. A page with queued work made the retry loop try again at once: Teams ran 127,834
//! checks in 600 s, and each one compiled a new script.

mod common;

use bare_drive::run::{Options, Redactor, run};
use bare_drive::steps::parse;
use std::collections::HashMap;
use std::time::Duration;

fn route(_: &str, _: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    (200, "text/html", b"<!DOCTYPE html><title>t</title><script>(function f() { setTimeout(f, 1) })()</script>".to_vec())
}

#[test]
fn a_busy_page_does_not_make_the_js_check_run_in_a_tight_loop() {
    let origin = common::serve_route(route);
    let json = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let vars = HashMap::from([("ORIGIN".to_string(), origin)]);
            // The first check counts its own runs in the page; the second step reads the count.
            let steps = parse("open ${ORIGIN}/\nexpect js \"(window.n = (window.n || 0) + 1) && (window.__t ||= Date.now()) && Date.now() - window.__t > 1000\"\nexpect js \"window.n <= 60\"", &vars).unwrap();
            let opt = Options { size: (800, 600), timeout: Duration::from_secs(10), out: None, window: false, progress: false };
            let mut red = Redactor::default();
            let rep = run(&steps, &opt, &mut red);
            (rep.ok, rep.json(&red))
        })
        .unwrap()
        .join()
        .unwrap();
    assert!(json.0, "{}", json.1);
}
