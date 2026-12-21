//! The idle collection of evacuation (`Browser::idle_collect`, `Page::tick`): the idle period starts at the last input or navigation,
//! and timer, network and message tasks do not end it. The collection runs once in each idle period, when the page took no input for
//! the idle time and ran no script for the quiet time, and it may move cells.

use crate::browser::{Browser, BrowserLimits};
use crate::eng::{Eng, Val};
use crate::eng_new::New;
use crate::page::{Page, Source};
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_millis(500);
const QUIET: Duration = Duration::from_millis(200);
/// The hotness window before the idle collection (`Realm::raw_evac_window`).
const WINDOW: Duration = Duration::from_millis(50);

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

/// A page with evacuation on, any gain, a short idle time and a short quiet time.
fn browser() -> Browser<New> {
    let mut b = Browser::<New>::make(bare_html::tree::parse("<!doctype html><p>idle</p>"), BrowserLimits::default(), Default::default(), Default::default()).unwrap();
    b.it.evac_min = Some(0);
    b.it.evac_idle = IDLE;
    b.it.evac_quiet = QUIET;
    b.it.evac_window = WINDOW;
    // The window is off by default (`BARE_COLD_SEG`): these tests are about it.
    b.it.set_evac_seg(true);
    b
}

fn wait_until(t: Instant) {
    std::thread::sleep(t.saturating_duration_since(Instant::now()) + Duration::from_millis(5));
}

/// Run a timer callback: a task that runs script, as the timers of a page that the user left.
fn timer(b: &mut Browser<New>) {
    b.run_script("setTimeout(() => { globalThis.ticks = (globalThis.ticks || 0) + 1 }, 0)").unwrap();
    b.run_scheduled_tasks(10).unwrap();
}

#[test]
fn a_timer_keeps_the_idle_period_and_an_input_ends_it() {
    big(|| {
        let mut p = Page::new(Source::Browser(Box::new(browser().into())), (200, 150));
        let b = p.browser().unwrap();
        let from = b.active;
        assert_eq!(b.idle_due(), Some(from + IDLE));
        timer(b);
        assert_eq!(b.idle_due(), Some(from + IDLE), "a timer task ended the idle period");
        // A timer that the page loop runs keeps it too.
        b.run_script("setTimeout(() => {}, 0)").unwrap();
        p.tick();
        let b = p.browser().unwrap();
        assert_eq!(b.active, from);
        assert_eq!(b.idle_due(), Some(from + IDLE), "a task of the page loop ended the idle period");
        std::thread::sleep(Duration::from_millis(5));
        p.handle(bare_window::Event::PointerLeave);
        let b = p.browser().unwrap();
        assert!(b.active > from, "an input kept the idle period");
        assert_eq!(b.idle_due(), Some(b.active + IDLE));
    });
}

#[test]
fn the_collection_waits_for_no_script_and_moves_cells() {
    big(|| {
        let mut b = browser();
        // Sparse blocks: half of the cells die.
        b.run_script("var list = [], junk = []; for (var i = 0; i < 20000; i++) { list.push({ n: i }); junk.push({ n: i }); } junk = null;").unwrap();
        wait_until(b.active + IDLE);
        // The user is idle, but a timer ran script just now: the collection waits for the quiet time.
        timer(&mut b);
        let ran = b.it.raw_evac_idle().and_then(|(r, ..)| r).expect("a timer callback is a script run");
        let n = b.it.collections;
        assert!(!b.idle_collect().unwrap(), "collected right after a script run");
        assert_eq!(b.it.collections, n);
        assert_eq!(b.idle_due(), Some(ran + QUIET));
        wait_until(ran + QUIET);
        // The hotness window opens first: the collection waits for it, and the page loop wakes at its end.
        assert!(!b.idle_collect().unwrap(), "collected before the hotness window");
        assert_eq!(b.it.collections, n);
        let end = b.idle_due().expect("the loop wakes at the end of the window");
        wait_until(end);
        assert!(b.idle_collect().unwrap(), "no collection after the quiet time and the window");
        assert_eq!(b.it.collections, n + 1);
        assert!(b.it.last_evac.moved_cells > 0, "the gate of the engine refused the idle collection: {:?}", b.it.last_evac);
        let ok = b.run_script("var bad = 0; for (var i = 0; i < list.length; i++) if (list[i].n !== i) bad++; bad === 0").unwrap();
        assert!(matches!(New::kind(ok), Val::Bool(true)), "the moved cells lost their values");
        // Once in an idle period: timers go on, and no second collection runs.
        assert_eq!(b.idle_due(), None);
        timer(&mut b);
        std::thread::sleep(QUIET + Duration::from_millis(50));
        assert!(!b.idle_collect().unwrap());
        assert_eq!(b.it.collections, n + 1);
    });
}

#[test]
fn the_page_loop_wakes_for_the_idle_collection() {
    big(|| {
        let mut p = Page::new(Source::Browser(Box::new(browser().into())), (200, 150));
        let n = p.browser().unwrap().it.collections;
        // Nothing is queued: the page is quiet, and the loop wakes for the idle collection (`Page::idle_wake`).
        let (ran, next) = p.tick();
        assert_eq!((ran, next), (false, None), "the idle collection is not work of the page");
        let wake = p.idle_wake().expect("the loop wakes for the idle collection");
        assert_eq!(p.browser().unwrap().it.collections, n);
        wait_until(wake);
        // The first wake opens the hotness window; the loop wakes again at its end and collects.
        p.tick();
        assert_eq!(p.browser().unwrap().it.collections, n);
        let end = p.idle_wake().expect("the loop wakes at the end of the window");
        wait_until(end);
        p.tick();
        assert_eq!(p.browser().unwrap().it.collections, n + 1);
        assert_eq!(p.idle_wake(), None, "nothing more to wake for while idle");
        p.tick();
        assert_eq!((p.browser().unwrap().it.collections, p.idle_wake()), (n + 1, None));
    });
}

#[test]
fn the_children_share_the_input_of_the_top_page() {
    big(|| {
        let mut b = browser();
        assert_eq!(b.dom.kids.input(), None);
        b.dom.kids.configure(BrowserLimits::default(), bare_net::http::Client::new(), Default::default(), Default::default(), None);
        b.note_input();
        let shared = b.dom.kids.input().expect("the stamp of the children");
        // The shared stamp has a resolution of 1 ms.
        let gap = shared.max(b.active) - shared.min(b.active);
        assert!(gap < Duration::from_millis(2), "{shared:?} {:?}", b.active);
    });
}
