//! `performance.measure` finds a mark by name. The results below are the same before and after the map of the latest start time of each name.

use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn run(src: &str) -> String {
    let src = src.to_owned();
    big(move || {
        let mut b = Browser::new(tree::parse("<p>x</p>"), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
        b.use_virtual_clock_at(1000.0).unwrap();
        match b.run_script(&src) {
            Ok(v) => b.it.display(v),
            Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
            Err(e) => format!("other:{e:?}"),
        }
    })
}

/// `start` and `duration` of the last measure, and its name.
const LAST: &str = "var m = performance.getEntriesByType('measure'); m = m[m.length - 1]; [m.name, m.startTime, m.duration].join()";

#[test]
fn a_measure_reads_the_start_of_a_mark_by_name() {
    assert_eq!(run(&format!("performance.mark('a', {{ startTime: 10 }}); performance.mark('b', {{ startTime: 25 }}); performance.measure('m', 'a', 'b'); {LAST}")), "m,10,15");
    assert_eq!(run(&format!("performance.mark('a', {{ startTime: 10 }}); performance.measure('m', 'a'); var m = performance.getEntriesByType('measure')[0]; [m.startTime, m.duration > 0].join()")), "10,true");
    assert_eq!(run(&format!("performance.mark('a', {{ startTime: 10 }}); performance.measure('m', {{ start: 'a', end: 30 }}); {LAST}")), "m,10,20");
    assert_eq!(run(&format!("performance.mark('a', {{ startTime: 10 }}); performance.mark('b', {{ startTime: 25 }}); performance.measure('m', {{ start: 'a', end: 'b' }}); {LAST}")), "m,10,15");
}

#[test]
fn marks_with_the_same_name_use_the_latest() {
    // The latest by order of creation, not by time.
    assert_eq!(run(&format!("performance.mark('a', {{ startTime: 10 }}); performance.mark('a', {{ startTime: 40 }}); performance.mark('a', {{ startTime: 20 }}); performance.measure('m', 'a', 50); {LAST}")), "m,20,30");
    assert_eq!(run(&format!("performance.mark('a', {{ startTime: 10 }}); performance.measure('m1', 'a', 50); performance.mark('a', {{ startTime: 30 }}); performance.measure('m2', 'a', 50); performance.getEntriesByType('measure').map(function (e) {{ return e.name + ':' + e.startTime; }}).join()")), "m1:10,m2:30");
}

#[test]
fn clear_marks_with_and_without_a_name() {
    assert_eq!(run("performance.mark('a', { startTime: 10 }); performance.mark('a', { startTime: 20 }); performance.mark('b', { startTime: 5 }); performance.clearMarks('a'); try { performance.measure('m', 'a', 50); } catch (e) { var one = e.name + ':' + e.message; } performance.measure('n', 'b', 50); one + '|' + performance.getEntriesByType('measure')[0].startTime"), "SyntaxError:Failed to execute 'measure' on 'Performance': The mark 'a' does not exist.|5");
    assert_eq!(run("performance.mark('a', { startTime: 10 }); performance.mark('b', { startTime: 5 }); performance.clearMarks(); var out = []; ['a', 'b'].forEach(function (n) { try { performance.measure('m', n, 50); out.push('ok'); } catch (e) { out.push(e.name); } }); out.join()"), "SyntaxError,SyntaxError");
    // A mark made again after a clear is the one that counts.
    assert_eq!(run(&format!("performance.mark('a', {{ startTime: 10 }}); performance.clearMarks('a'); performance.mark('a', {{ startTime: 77 }}); performance.measure('m', 'a', 80); {LAST}")), "m,77,3");
    assert_eq!(run(&format!("performance.mark('a', {{ startTime: 10 }}); performance.clearMarks(); performance.mark('a', {{ startTime: 60 }}); performance.measure('m', 'a', 80); {LAST}")), "m,60,20");
    // A clear of measures keeps the marks. A clear of marks of another name keeps this one.
    assert_eq!(run(&format!("performance.mark('a', {{ startTime: 10 }}); performance.measure('m', 'a', 50); performance.clearMeasures(); performance.clearMarks('zzz'); performance.measure('m2', 'a', 50); {LAST}")), "m2,10,40");
    // A measure with the name of a mark is not a mark.
    assert_eq!(run("performance.mark('x', { startTime: 1 }); performance.measure('y', 'x', 5); try { performance.measure('z', 'y', 9); 'ok' } catch (e) { e.name }"), "SyntaxError");
    assert_eq!(run("performance.mark('a', { startTime: 10 }); performance.clearMarks('a'); performance.mark('a', { startTime: 12 }); performance.clearMarks('a'); try { performance.measure('m', 'a', 50); 'ok' } catch (e) { e.name }"), "SyntaxError");
}

#[test]
fn the_names_of_performance_timing_and_a_missing_mark() {
    assert_eq!(run(&format!("performance.measure('m', 'navigationStart', 50); {LAST}")), "m,0,50");
    assert_eq!(run(&format!("performance.mark('domComplete'); 1")), "throw:SyntaxError:Failed to execute 'mark' on 'Performance': 'domComplete' is part of the PerformanceTiming interface, and cannot be used as a mark name.");
    assert_eq!(run("try { performance.measure('m', 'redirectStart'); 'ok' } catch (e) { e.name }"), "InvalidAccessError");
    assert_eq!(run("try { performance.measure('m', 'nope'); 'ok' } catch (e) { e.name + ':' + e.message }"), "SyntaxError:Failed to execute 'measure' on 'Performance': The mark 'nope' does not exist.");
    assert_eq!(run("performance.mark('1', { startTime: 3 }); performance.measure('m', 1, 9); var m = performance.getEntriesByType('measure')[0]; [m.startTime, m.duration].join()"), "1,8");
}

#[test]
fn many_marks_and_measures_keep_every_result() {
    assert_eq!(run("for (var i = 0; i < 300; i++) { performance.mark('s' + i, { startTime: i }); performance.mark('e' + i, { startTime: i * 2 + 1 }); performance.measure('m' + i, 's' + i, 'e' + i); } var m = performance.getEntriesByType('measure'); [m.length, m[299].duration, m[150].startTime].join()"), "300,300,150");
    // The kept entries are capped: a mark past the cap is returned but a later measure does not find it.
    assert_eq!(run("for (var i = 0; i < 50000; i++) performance.mark('k' + i); var out = []; ['k49999', 'k0'].forEach(function (n) { try { performance.measure('m', n); out.push('ok'); } catch (e) { out.push(e.name); } }); var late = performance.mark('late'); try { performance.measure('m', 'late'); out.push('ok'); } catch (e) { out.push(e.name); } out.join()"), "ok,ok,SyntaxError");
}
