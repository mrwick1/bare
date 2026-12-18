//! A navigation of a live session (`ready_wait`) ends at the `load` event plus a short quiet check, not when the network is idle. A
//! request that the page starts after `load` (a beacon, a slow module) does not hold the step. A reply that comes soon after `load`
//! still renders before the step ends.

mod common;

use bare_drive::run::{Options, Redactor, Session};
use bare_drive::steps::parse;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const SLOW: &str = r#"<!doctype html><title>slow</title><p>content</p><script>
addEventListener('load', function () { fetch('/slow') });
</script>"#;

const SOON: &str = r#"<!doctype html><title>soon</title><p>content</p><div id=out></div><script>
addEventListener('load', function () {
  fetch('/soon').then(function (r) { return r.text() }).then(function (t) { document.getElementById('out').textContent = t });
});
</script>"#;

fn route(_: &str, target: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    match target {
        "/slow" => {
            std::thread::sleep(Duration::from_secs(5));
            (200, "text/plain", b"late".to_vec())
        }
        "/soon" => {
            std::thread::sleep(Duration::from_millis(50));
            (200, "text/plain", b"rendered".to_vec())
        }
        "/soon.html" => (200, "text/html", SOON.as_bytes().to_vec()),
        _ => (200, "text/html", SLOW.as_bytes().to_vec()),
    }
}

fn run(f: impl FnOnce(String) + Send + 'static) {
    let origin = common::serve_route(route);
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || f(origin)).unwrap().join().unwrap();
}

fn step(s: &mut Session, line: &str, origin: &str, opt: &Options, red: &mut Redactor) -> Duration {
    let vars = HashMap::from([("ORIGIN".to_string(), origin.to_string())]);
    let t = Instant::now();
    for st in parse(line, &vars).unwrap() {
        assert!(s.step(&st, opt, red), "{line}");
    }
    t.elapsed()
}

#[test]
fn a_request_after_load_does_not_hold_the_navigation() {
    run(|origin| {
        let opt = Options { size: (800, 600), timeout: Duration::from_secs(10), out: None, window: false, progress: false };
        let mut red = Redactor::default();
        let mut s = Session::new(&opt);
        s.ready_wait = true;
        for line in ["open ${ORIGIN}/a", "goto ${ORIGIN}/b"] {
            let took = step(&mut s, line, &origin, &opt, &mut red);
            assert!(took < Duration::from_millis(2500), "{line} took {took:?}: the request after load held it");
        }
    });
}

#[test]
fn a_reply_soon_after_load_renders_before_the_step_ends() {
    run(|origin| {
        let opt = Options { size: (800, 600), timeout: Duration::from_secs(10), out: None, window: false, progress: false };
        let mut red = Redactor::default();
        let mut s = Session::new(&opt);
        s.ready_wait = true;
        step(&mut s, "open ${ORIGIN}/soon.html", &origin, &opt, &mut red);
        assert_eq!(s.eval("document.getElementById('out').textContent".into()).unwrap(), "rendered");
    });
}
