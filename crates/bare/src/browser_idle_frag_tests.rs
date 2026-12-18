//! The re-compaction of a fragmented heap in an idle period (`browser_idle_frag.rs`, `Browser::idle_collect`).

use crate::browser::{Browser, BrowserLimits};
use crate::browser_idle_frag::{Frag, FragState};
use crate::eng_new::New;
use std::time::{Duration, Instant};

const MIB: usize = 1 << 20;
const IDLE: Duration = Duration::from_millis(300);
const QUIET: Duration = Duration::from_millis(100);

fn cfg() -> Frag {
    Frag { ratio: 1.5, slack: 32 * MIB, cooldown: Duration::from_secs(60), max: 3, regrow: 64 * MIB }
}

/// An idle period whose idle collection ran 61 s ago.
fn old() -> (FragState, Instant) {
    let now = Instant::now();
    let mut st = FragState::default();
    st.start(now);
    (st, now + Duration::from_secs(61))
}

#[test]
fn a_fragmented_heap_is_due() {
    let (st, now) = old();
    assert!(cfg().due(400 * MIB, 200 * MIB, &st, now));
    assert!(cfg().due(300 * MIB, 200 * MIB, &st, now), "ratio 1.5 and slack 100 MiB");
    assert!(!cfg().due(299 * MIB, 200 * MIB, &st, now), "ratio under 1.5");
    assert!(!cfg().due(100 * MIB, 70 * MIB, &st, now), "slack 30 MiB, ratio 1.43");
}

#[test]
fn a_tiny_heap_is_not_due() {
    let (st, now) = old();
    // Ratio 4, but only 30 MiB to give back.
    assert!(!cfg().due(40 * MIB, 10 * MIB, &st, now));
    assert!(!cfg().due(31 * MIB, 0, &st, now));
}

#[test]
fn the_cooldown_stops_quick_repeats() {
    let start = Instant::now();
    let mut st = FragState::default();
    st.start(start);
    let f = cfg();
    assert!(!f.due(400 * MIB, 100 * MIB, &st, start + Duration::from_secs(59)), "59 s after the idle collection");
    assert!(f.due(400 * MIB, 100 * MIB, &st, start + Duration::from_secs(60)));
    st.done(start + Duration::from_secs(60), 150 * MIB);
    assert!(!f.due(400 * MIB, 100 * MIB, &st, start + Duration::from_secs(119)), "59 s after the re-compaction");
    assert!(f.due(400 * MIB, 100 * MIB, &st, start + Duration::from_secs(120)));
}

#[test]
fn the_cap_holds_unless_the_heap_grows_again() {
    let start = Instant::now();
    let mut st = FragState::default();
    st.start(start);
    let f = cfg();
    let mut t = start;
    for _ in 0..3 {
        t += Duration::from_secs(60);
        assert!(f.due(300 * MIB, 100 * MIB, &st, t));
        st.done(t, 250 * MIB);
    }
    t += Duration::from_secs(60);
    assert!(!f.due(300 * MIB, 100 * MIB, &st, t), "a fourth re-compaction in one idle period");
    assert!(!f.due(313 * MIB, 100 * MIB, &st, t), "63 MiB of growth");
    assert!(f.due(314 * MIB, 100 * MIB, &st, t), "64 MiB of growth since the last one");
    // A new idle period resets the count.
    st.start(t);
    assert!(f.due(300 * MIB, 100 * MIB, &st, t + Duration::from_secs(60)));
}

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

/// A page with evacuation on, short idle times, and re-compaction of any heap after `cooldown`, at most `max` times.
fn browser(cooldown: Duration, max: u32) -> Browser<New> {
    let mut b = Browser::<New>::make(bare_html::tree::parse("<!doctype html><p>idle</p>"), BrowserLimits::default(), Default::default(), Default::default()).unwrap();
    b.it.evac_min = Some(0);
    b.it.evac_idle = IDLE;
    b.it.evac_quiet = QUIET;
    b.frag_cfg = Frag { ratio: 0.0, slack: 0, cooldown, max, regrow: usize::MAX / 2 };
    b
}

fn wait_until(t: Instant) {
    std::thread::sleep(t.saturating_duration_since(Instant::now()) + Duration::from_millis(5));
}

/// Let the first idle collection of the period run.
fn first(b: &mut Browser<New>) {
    wait_until(b.idle_due().unwrap());
    assert!(b.idle_collect().unwrap(), "no idle collection");
}

#[test]
fn a_page_compacts_again_after_the_cooldown() {
    big(|| {
        let mut b = browser(Duration::from_millis(100), 3);
        first(&mut b);
        let n = b.it.collections;
        assert!(!b.idle_collect().unwrap(), "re-compacted inside the cooldown");
        assert_eq!(b.it.collections, n);
        std::thread::sleep(Duration::from_millis(110));
        assert!(b.idle_collect().unwrap(), "no re-compaction after the cooldown");
        assert_eq!(b.it.collections, n + 1);
        assert_eq!(b.frag.n, 1);
        assert!(!b.idle_collect().unwrap(), "re-compacted inside the cooldown of the re-compaction");
    });
}

#[test]
fn an_active_user_stops_the_re_compaction() {
    big(|| {
        let mut b = browser(Duration::ZERO, 3);
        first(&mut b);
        b.active = Instant::now();
        let n = b.it.collections;
        assert!(!b.idle_collect().unwrap(), "re-compacted while the user is active");
        assert_eq!(b.it.collections, n);
    });
}

#[test]
fn input_resets_the_cap() {
    big(|| {
        let mut b = browser(Duration::ZERO, 1);
        first(&mut b);
        assert!(b.idle_collect().unwrap(), "no re-compaction");
        let n = b.it.collections;
        assert!(!b.idle_collect().unwrap(), "re-compacted over the cap");
        assert_eq!(b.it.collections, n);
        // An input or a navigation starts a new idle period: its idle collection and one re-compaction run again.
        b.active = Instant::now();
        first(&mut b);
        assert_eq!(b.frag.n, 0);
        assert!(b.idle_collect().unwrap(), "the cap did not reset");
        assert_eq!(b.frag.n, 1);
    });
}
