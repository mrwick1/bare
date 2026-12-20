//! The re-compaction of a fragmented heap in an idle period (`browser_idle_frag.rs`, `Browser::idle_collect`).

use crate::browser::{Browser, BrowserLimits};
use crate::browser_idle_frag::{Frag, FragState};
use crate::eng_new::New;
use std::time::{Duration, Instant};

const MIB: usize = 1 << 20;
const IDLE: Duration = Duration::from_millis(300);
const QUIET: Duration = Duration::from_millis(100);

fn cfg() -> Frag {
    Frag { ratio: 1.5, slack: 32 * MIB, cooldown: Duration::from_secs(60) }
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
fn a_pass_repeats_only_after_the_heap_grows() {
    let start = Instant::now();
    let mut st = FragState::default();
    st.start(start);
    let f = cfg();
    let t = start + Duration::from_secs(60);
    assert!(f.due(300 * MIB, 100 * MIB, &st, t), "the first re-compaction of the idle period");
    // The pass left blocks too full to move: 250 MiB for 100 MiB live.
    st.done(t, 250 * MIB);
    let t = t + Duration::from_secs(60);
    assert!(!f.due(250 * MIB, 100 * MIB, &st, t), "no new block since the last pass");
    assert!(!f.due(281 * MIB, 100 * MIB, &st, t), "31 MiB of growth");
    assert!(f.due(282 * MIB, 100 * MIB, &st, t), "32 MiB of growth since the last one");
    // A new idle period forgets the last pass.
    st.start(t);
    assert!(f.due(250 * MIB, 100 * MIB, &st, t + Duration::from_secs(60)));
}

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

/// A page with evacuation on, short idle times, and re-compaction of any heap after `cooldown`.
fn browser(cooldown: Duration) -> Browser<New> {
    let mut b = Browser::<New>::make(bare_html::tree::parse("<!doctype html><p>idle</p>"), BrowserLimits::default(), Default::default(), Default::default()).unwrap();
    b.it.evac_min = Some(0);
    b.it.evac_idle = IDLE;
    b.it.evac_quiet = QUIET;
    b.frag_cfg = Frag { ratio: 0.0, slack: 0, cooldown };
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
        let mut b = browser(Duration::from_millis(100));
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
        let mut b = browser(Duration::ZERO);
        first(&mut b);
        b.active = Instant::now();
        let n = b.it.collections;
        assert!(!b.idle_collect().unwrap(), "re-compacted while the user is active");
        assert_eq!(b.it.collections, n);
    });
}

#[test]
fn input_starts_a_new_count() {
    big(|| {
        let mut b = browser(Duration::ZERO);
        first(&mut b);
        assert!(b.idle_collect().unwrap(), "no re-compaction");
        assert_eq!(b.frag.n, 1);
        // An input or a navigation starts a new idle period: its idle collection runs again, and the count starts at 0.
        b.active = Instant::now();
        first(&mut b);
        assert_eq!(b.frag.n, 0);
        assert!(b.idle_collect().unwrap(), "no re-compaction in the new idle period");
        assert_eq!(b.frag.n, 1);
    });
}
