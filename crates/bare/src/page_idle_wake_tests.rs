//! `Page::idle_wake` as the window loops (`shell.rs`, `control.rs`) use it: they sleep until the earliest of the page's due time
//! and `idle_wake`, and call `tick` again at each wake.

use crate::browser::{Browser, BrowserLimits};
use crate::eng_new::New;
use crate::page::{Page, Source};
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_millis(400);
const WINDOW: Duration = Duration::from_millis(150);

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

fn page() -> Page {
    let mut b = Browser::<New>::make(bare_html::tree::parse("<!doctype html><p>idle</p>"), BrowserLimits::default(), Default::default(), Default::default()).unwrap();
    b.it.evac_min = Some(0);
    b.it.evac_idle = IDLE;
    b.it.evac_quiet = Duration::from_millis(100);
    b.it.evac_window = WINDOW;
    // The window is off by default (`BARE_COLD_SEG`): these tests are about it.
    b.it.set_evac_seg(true);
    Page::new(Source::Browser(Box::new(b.into())), (200, 150))
}

#[test]
fn the_window_loop_wakes_at_the_idle_gate_and_at_the_end_of_the_window() {
    big(|| {
        let mut p = page();
        let (n, start) = { let b = p.browser().unwrap(); (b.it.collections, b.active) };
        p.tick();
        let gate = p.idle_wake().expect("the first wake is the idle gate");
        assert!(gate >= start + IDLE, "the gate is before the idle time");
        std::thread::sleep(gate.saturating_duration_since(Instant::now()) + Duration::from_millis(5));
        // At the gate the tick opens the window: the next wake is the end of the window, later than now, and not before the gate.
        p.tick();
        assert_eq!(p.browser().unwrap().it.collections, n, "the collection ran before the window ended");
        let end = p.idle_wake().expect("the loop wakes at the end of the window");
        assert!(end > Instant::now() && end > gate, "the wake is not in the future");
        assert!(end <= Instant::now() + WINDOW + Duration::from_millis(50), "the wake is later than the window");
        // The wake does not move while the window is open.
        assert_eq!(p.idle_wake(), Some(end));
        std::thread::sleep(end.saturating_duration_since(Instant::now()) + Duration::from_millis(5));
        p.tick();
        assert_eq!(p.browser().unwrap().it.collections, n + 1, "the wake at the end of the window did not collect");
        assert_eq!(p.idle_wake(), None);
    });
}
