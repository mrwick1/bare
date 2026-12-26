//! The names of `PerformanceTiming` in `performance.measure` and `mark`. The errors are the texts of Chrome (headless, 2026-12-26).
use crate::browser::{Browser, BrowserLimits};
use crate::eng_new::Peek;

fn check(source: &str, expected: &str) {
    let mut b = Browser::new(bare_html::tree::parse("<body>"), BrowserLimits::default(), Default::default(), Default::default()).unwrap();
    let v = b.run_script(&format!("(function () {{ try {{ return {source} }} catch (e) {{ return e.name + ': ' + e.message }} }})()")).expect(source);
    assert_eq!(b.it.display(v), expected, "{source}");
}

#[test]
fn measure_takes_a_timing_name() {
    check("['fetchStart', 'navigationStart', 'loadEventEnd'].map(function (n) { return performance.measure('a', n).startTime === performance.timing[n] - performance.timing.navigationStart; }).join()", "true,true,true");
    check("performance.measure('a', { start: 'domLoading', end: 'loadEventEnd' }).duration", "0");
    check("performance.measure('a', 'redirectStart')", "InvalidAccessError: Failed to execute 'measure' on 'Performance': 'redirectStart' is empty: either the event hasn't happened yet, or it would provide cross-origin timing information.");
    check("performance.measure('a', 'toJSON')", "SyntaxError: Failed to execute 'measure' on 'Performance': The mark 'toJSON' does not exist.");
}

#[test]
fn a_mark_cannot_have_a_timing_name() {
    check("performance.mark('fetchStart')", "SyntaxError: Failed to execute 'mark' on 'Performance': 'fetchStart' is part of the PerformanceTiming interface, and cannot be used as a mark name.");
}
