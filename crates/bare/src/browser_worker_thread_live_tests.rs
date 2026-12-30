//! Dedicated workers of a live page that is not cross-origin isolated: each runs on its own thread (`browser_child_thread.rs`), and a script of
//! the page sees no difference but the time.

use crate::browser_loader::PageLimits;
use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};
use std::time::{Duration, Instant};

/// A loop of `ms` milliseconds.
const SPIN: &str = "function spin(ms) { const end = performance.now() + ms; while (performance.now() < end); }";

/// Open a page with `script`, whose worker file `/w.js` is `worker`, and call `f` with the page.
fn page<T: Send + 'static>(script: &str, worker: &str, f: impl FnOnce(&mut Page) -> T + Send + 'static) -> T {
    let html = format!("<!DOCTYPE html><title>t</title><script>var log = [], hear = e => log.push(e.data); {SPIN}</script><script>{script}</script>");
    let worker = format!("{SPIN}\n{worker}");
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        let server = serve(move |path| match path {
            "/w.js" => Reply::js(worker.as_str()),
            "/" => Reply::new(200, Some("text/html"), html.as_str()),
            _ => Reply::new(404, Some("text/plain"), "no"),
        });
        let mut config = SessionConfig::new(&server.url("/"));
        config.page = PageLimits { quiet: Duration::ZERO, ..config.page };
        f(&mut Page::open_cfg(config, (800, 600)).unwrap())
    }).unwrap().join().unwrap()
}

fn js(p: &mut Page, src: &str) -> String {
    p.browser().map(|b| b.run_script(src).map(|v| b.it.display(v)).unwrap_or_default()).unwrap_or_default()
}

/// Tick until `until` is true for the page, for at most 10 s. Gives the longest tick.
fn run(p: &mut Page, mut until: impl FnMut(&mut Page) -> bool) -> Duration {
    let (end, mut longest) = (Instant::now() + Duration::from_secs(10), Duration::ZERO);
    while !until(p) {
        assert!(Instant::now() < end, "timeout: {}", js(p, "String(log)"));
        let start = Instant::now();
        let (_, next) = p.tick();
        longest = longest.max(start.elapsed());
        p.nap(next, Duration::from_millis(1), Duration::from_millis(20));
    }
    longest
}

fn log_has(what: &str) -> impl FnMut(&mut Page) -> bool {
    let src = format!("String(log.includes({what:?}))");
    move |p| js(p, &src) == "true"
}

#[test]
fn a_busy_worker_does_not_hold_the_page() {
    let longest = page("var w = new Worker('/w.js'); w.onmessage = hear; w.postMessage(1)", "onmessage = () => { spin(800); postMessage('done') }", |p| run(p, log_has("done")));
    assert!(longest < Duration::from_millis(500), "a tick took {longest:?}");
}

#[test]
fn messages_keep_their_order_and_all_arrive() {
    let got = page("var w = new Worker('/w.js'); w.onmessage = hear; for (let i = 0; i < 200; i++) w.postMessage(i); w.postMessage('end')", "onmessage = e => postMessage(e.data)", |p| {
        run(p, log_has("end"));
        js(p, "String(log.length === 201 && log.slice(0, 200).every((x, i) => x === i))")
    });
    assert_eq!(got, "true");
}

#[test]
fn a_page_with_thread_workers_is_not_isolated() {
    let got = page("var w = new Worker('/w.js'); w.onmessage = hear; log.push(crossOriginIsolated + typeof SharedArrayBuffer)", "postMessage(crossOriginIsolated + typeof SharedArrayBuffer); postMessage('end')", |p| {
        run(p, log_has("end"));
        js(p, "String(log)")
    });
    assert_eq!(got, "falseundefined,falseundefined,end");
}

#[test]
fn the_console_and_the_listener_errors_of_a_worker_reach_the_page() {
    let (console, reports) = page("var w = new Worker('/w.js'); w.onmessage = hear; w.postMessage(1)", "console.warn('hello', 7); addEventListener('message', () => { throw new Error('bad') }); addEventListener('message', () => postMessage('end'))", |p| {
        run(p, log_has("end"));
        let b = p.browser().unwrap();
        let records = b.take_console_records();
        let console: Vec<String> = records.iter().map(|r| b.format_console_record(r).unwrap()).collect();
        (console.join("\n"), b.take_reports())
    });
    assert!(console.contains("/w.js: hello 7"), "{console}");
    assert!(reports.iter().any(|r| r.message.contains("/w.js: Error: bad")), "{reports:?}");
}

#[test]
fn a_page_is_not_idle_while_its_worker_runs() {
    page("var w = new Worker('/w.js'); w.onmessage = hear; w.postMessage(1)", "onmessage = () => { spin(500); postMessage('done') }", |p| {
        run(p, |p| p.idle().is_ok());
        assert_eq!(js(p, "String(log)"), "done");
        // Idle: the page sleeps.
        let end = Instant::now() + Duration::from_millis(300);
        let mut turns = 0;
        while Instant::now() < end {
            let (now, next) = p.tick();
            turns += usize::from(now);
            p.nap(next, Duration::ZERO, Duration::from_millis(20));
        }
        assert!(turns < 20, "{turns} turns");
    });
}

#[test]
fn a_page_does_not_spin_while_a_port_message_waits_for_a_busy_worker() {
    let script = "var w = new Worker('/w.js'), c = new MessageChannel(); w.onmessage = hear; c.port1.onmessage = hear; w.postMessage(0, [c.port2]);
        setTimeout(() => { w.postMessage(1); c.port1.postMessage('a') }, 100)";
    let worker = "onmessage = e => { if (e.data) return spin(600); const p = e.ports[0]; p.onmessage = m => p.postMessage('port ' + m.data); postMessage('up') }";
    let turns = page(script, worker, |p| {
        run(p, log_has("up"));
        let mut turns = 0;
        while js(p, "String(log.includes('port a'))") != "true" && turns < 1000 {
            turns += usize::from(p.tick().0);
            p.nap(None, Duration::ZERO, Duration::from_millis(5));
        }
        turns
    });
    assert!(turns < 100, "{turns} turns");
}

#[test]
fn terminate_ends_the_thread_of_an_endless_loop() {
    page("var w = new Worker('/w.js'); w.onmessage = hear; w.postMessage(1)", "onmessage = () => { postMessage('in'); for (;;); }", |p| {
        run(p, log_has("in"));
        let thread = p.browser().unwrap().dom.kids.threaded_status().expect("a worker thread");
        js(p, "w.onmessage = w.onerror = () => log.push('no'); w.terminate(); setTimeout(() => log.push('end'), 50)");
        run(p, log_has("end"));
        run(p, |_| thread.load(std::sync::atomic::Ordering::Acquire) != 0);
        assert_eq!(js(p, "String(log)"), "in,end");
    });
}

#[test]
fn a_deep_recursion_in_a_worker_is_an_error() {
    let got = page("var w = new Worker('/w.js'); w.onmessage = hear", "function f(o) { return [o].map(f) } try { f(1) } catch (e) { postMessage(e.name) } postMessage('end')", |p| {
        run(p, log_has("end"));
        js(p, "String(log)")
    });
    assert_eq!(got, "RangeError,end");
}

#[test]
fn a_worker_of_a_worker_answers() {
    let got = page("var w = new Worker('/w.js'); w.onmessage = hear", "const w = new Worker('data:text/javascript,postMessage(1)'); w.onmessage = e => postMessage('outer ' + e.data)", |p| {
        run(p, |p| js(p, "String(log.length)") == "1");
        js(p, "String(log)")
    });
    assert_eq!(got, "outer 1");
}
