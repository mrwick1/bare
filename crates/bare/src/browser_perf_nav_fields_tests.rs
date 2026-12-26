//! Tests of the network phase fields of the navigation entry (Navigation Timing 2, `PerformanceResourceTiming`).
//! Google sign-in rounds `fetchStart`, `responseEnd` and the other phase times into int32 fields and throws on `NaN`.

use crate::browser_loader_tests::{big, page, quick};

#[test]
fn the_navigation_entry_has_every_phase_time_as_a_number() {
    big(|| {
        let html = "<script>var log = []; addEventListener('load', function () { setTimeout(function () {
            var e = performance.getEntriesByType('navigation')[0];
            var t = ['workerStart', 'redirectStart', 'redirectEnd', 'fetchStart', 'domainLookupStart', 'domainLookupEnd', 'connectStart',
                     'connectEnd', 'secureConnectionStart', 'requestStart', 'responseStart', 'responseEnd', 'unloadEventStart', 'unloadEventEnd',
                     'transferSize', 'encodedBodySize', 'decodedBodySize', 'redirectCount'];
            log.push(t.filter(function (k) { return typeof e[k] !== 'number' || !Number.isFinite(e[k]) }).join() || 'ok');
            log.push(e.fetchStart <= e.responseEnd && e.responseEnd <= e.domInteractive);
            log.push(e.initiatorType + ',' + typeof e.nextHopProtocol);
        }) })</script><p>x</p>";
        let (log, _, _) = page(html, vec![], quick());
        assert_eq!(log, "ok|true|navigation,string");
    });
}
