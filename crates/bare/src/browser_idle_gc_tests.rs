//! The idle collection of evacuation (`Browser::idle_collect`, `Page::tick`): one host collection when the page was idle for the idle
//! time of the engine, and only one in each idle period.

use crate::browser::{Browser, BrowserLimits};
use crate::eng_new::New;
use crate::page::{Page, Source};
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_millis(300);

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

/// A page with evacuation on and a short idle time.
fn browser() -> Browser<New> {
    let mut b = Browser::<New>::make(bare_html::tree::parse("<!doctype html><p>idle</p>"), BrowserLimits::default(), Default::default(), Default::default()).unwrap();
    b.it.evac_min = Some(4 << 20);
    b.it.evac_idle = IDLE;
    b
}

/// The engine's gate of a moving collection is open: no script ran from the top for the idle time (`Realm::raw_collect`).
fn gate_open(b: &Browser<New>) -> bool {
    let (ran, idle) = b.it.raw_evac_idle().expect("evacuation is on");
    ran.is_none_or(|t| t.elapsed() >= idle)
}

fn wait_until(t: Instant) {
    std::thread::sleep(t.saturating_duration_since(Instant::now()) + Duration::from_millis(5));
}

#[test]
fn collects_after_the_idle_time_and_not_before() {
    big(|| {
        let mut b = browser();
        // A timer callback is a script run: it starts the idle period of the engine too.
        b.run_script("setTimeout(() => { globalThis.ran = 1 }, 0)").unwrap();
        b.run_scheduled_tasks(10).unwrap();
        b.quiet = Instant::now();
        let n = b.it.collections;
        let due = b.idle_due().expect("due later");
        assert!(due > Instant::now());
        assert!(!b.idle_collect().unwrap(), "collected before the idle time");
        assert_eq!(b.it.collections, n);
        wait_until(due);
        assert!(gate_open(&b), "the engine saw a script run in the idle period");
        assert!(b.idle_collect().unwrap(), "no collection after the idle time");
        assert_eq!(b.it.collections, n + 1);
    });
}

#[test]
fn collects_once_in_each_idle_period() {
    big(|| {
        let mut b = browser();
        let n = b.it.collections;
        wait_until(b.idle_due().expect("due"));
        assert!(b.idle_collect().unwrap());
        assert_eq!(b.idle_due(), None);
        // The page stays idle: no second collection.
        std::thread::sleep(IDLE + Duration::from_millis(50));
        assert!(!b.idle_collect().unwrap());
        assert_eq!(b.it.collections, n + 1);
        // A script run starts a new idle period, with its own collection.
        b.run_script("setTimeout(() => {}, 0)").unwrap();
        b.run_scheduled_tasks(10).unwrap();
        let due = b.idle_due().expect("a new period");
        assert!(!b.idle_collect().unwrap());
        wait_until(due);
        assert!(b.idle_collect().unwrap());
        assert_eq!(b.it.collections, n + 2);
    });
}

#[test]
fn the_page_loop_wakes_for_the_idle_collection() {
    big(|| {
        let mut p = Page::new(Source::Browser(Box::new(browser().into())), (200, 150));
        let n = p.browser().unwrap().it.collections;
        // Nothing is queued: the next wake is the idle collection.
        let (ran, next) = p.tick();
        assert!(!ran);
        let next = next.expect("the loop wakes for the idle collection");
        assert_eq!(p.browser().unwrap().it.collections, n);
        wait_until(next);
        let (_, next) = p.tick();
        assert_eq!(p.browser().unwrap().it.collections, n + 1);
        assert_eq!(next, None, "nothing more to wake for while idle");
        let (_, next) = p.tick();
        assert_eq!((p.browser().unwrap().it.collections, next), (n + 1, None));
    });
}
