//! Tests of when the page loader collects (`browser_loader.rs`). A collection runs when `Browser::collect_due` says so, not at a
//! fixed round count. The test page counts the collections: each round makes a `WeakRef` to a fresh object, and the next round counts
//! it when the object is gone (a collection ran between the two rounds).

use crate::browser_loader::{PageLimits, Stop};
use crate::browser_loader_tests::{big, page, quick};

fn collections(body: &str, rounds: usize, limits: PageLimits) -> usize {
    let html = format!(
        "<script>var log = [], n = 0, c = 0, s = null;
         function f() {{ if (s && s.deref() === undefined) c++; s = new WeakRef({{}}); {body}
           if (++n < {rounds}) setTimeout(f, 0); else log.push(c); }}
         f();</script>"
    );
    let (log, r, _) = page(&html, vec![], limits);
    assert_eq!(r.stop, Stop::Settled, "{r:?}");
    log.parse().unwrap_or_else(|_| panic!("{log} {r:?}"))
}

#[test]
fn empty_timer_rounds_make_no_collection_of_their_own() {
    big(|| {
        let c = collections("", 800, quick());
        assert!(c <= 2, "{c} collections in 800 empty rounds");
    });
}

#[test]
fn script_garbage_is_still_collected() {
    big(|| {
        // About 1 MB of garbage in each of 200 rounds: the heap trigger asks.
        let c = collections("var g = []; for (var i = 0; i < 10000; i++) g.push({ x: i, y: 'q' + i });", 200, quick());
        assert!(c >= 5, "{c} collections for 200 MB of garbage");
    });
}

#[test]
fn detached_trees_are_still_collected() {
    big(|| {
        // The node arena grows and the script heap does not: the arena rule of `collect_due` asks.
        let c = collections("var d = document.createElement('div'); d.innerHTML = '<p>a<b>b</b><i>c</i></p>'.repeat(200);", 400, quick());
        assert!(c >= 1, "{c} collections for 400 detached trees");
    });
}

#[test]
fn listeners_are_still_collected() {
    big(|| {
        let c = collections("for (var i = 0; i < 50; i++) { var e = document.createElement('span'); e.addEventListener('click', function () {}); }", 400, quick());
        assert!(c >= 1, "{c} collections for 20000 listeners");
    });
}

#[test]
fn a_forced_period_still_works() {
    big(|| {
        let c = collections("", 100, PageLimits { collect_every: 10, ..quick() });
        assert!(c >= 9, "{c} collections with a period of 10 rounds");
    });
}
