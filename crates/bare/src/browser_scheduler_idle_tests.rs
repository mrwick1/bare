//! A settled turn does not walk the pending tasks (`Browser::idle_left`). Loopback page, virtual clock, `quiet` of 1 s.

use crate::browser_scheduler::IDLE_VISITS;
use crate::browser_session::*;
use crate::js_limits::EvalLimits;
use crate::resources::test_server::{Reply, serve};
use std::time::Duration;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

/// Run a page of 1,000 timers that are an hour away. Gives the visits of `idle_left` and the stop.
fn run_1000_timers(report_idle: bool) -> (usize, SessionStop) {
    let body = "<script>for (var i = 0; i < 1000; i++) setTimeout(function () {}, 3600000);</script>";
    let srv = serve(move |_| Reply::new(200, Some("text/html; charset=utf-8"), body));
    let mut c = SessionConfig::new(&srv.url("/"));
    c.virtual_clock = true;
    c.eval = EvalLimits { max_steps: 5_000_000, ..Default::default() };
    c.page.quiet = Duration::from_secs(1);
    c.page.report_idle = report_idle;
    IDLE_VISITS.with(|n| n.set(0));
    let r = Session::new(c).run();
    (IDLE_VISITS.with(|n| n.get()), r.stop)
}

#[test]
fn a_live_turn_does_not_visit_1000_pending_timers() {
    big(|| {
        let (visits, stop) = run_1000_timers(false);
        assert_eq!(stop, SessionStop::Page(crate::browser_loader::Stop::Settled));
        assert_eq!(visits, 0);
    });
}

#[test]
fn a_reported_turn_visits_the_1000_pending_timers() {
    big(|| {
        let (visits, stop) = run_1000_timers(true);
        assert_eq!(stop, SessionStop::Page(crate::browser_loader::Stop::Settled));
        assert!(visits >= 1000, "visits {visits}");
    });
}
