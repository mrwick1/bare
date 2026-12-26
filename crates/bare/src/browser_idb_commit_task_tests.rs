//! A transaction with no request left commits at the next task, not after a timer. A request that comes later in the same task
//! (an `await` chain of the `idb` wrapper) still belongs to the transaction.

use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

/// Run `setup`, then `drain` only (no clock step when `step` is 0.0) and give `out.join('|')`.
fn run(setup: &str, step: f64) -> (String, String) {
    let setup = setup.to_string();
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        let mut b = Browser::new(tree::parse("<body></body>"), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
        b.use_virtual_clock_at(1000.0).unwrap();
        b.set_document_url("https://web.example/").unwrap();
        js(&mut b, &format!("var out = []; var r = indexedDB.open('c', 1); r.onupgradeneeded = function () {{ r.result.createObjectStore('s'); r.result.createObjectStore('t') }};
          r.onsuccess = function () {{ var db = r.result; {setup} }};"));
        for _ in 0..400 {
            b.drain().unwrap();
            if step > 0.0 {
                b.advance_time(step, 10_000).unwrap();
            }
        }
        (js(&mut b, "out.join('|')"), js(&mut b, "performance.now()"))
    }).unwrap().join().unwrap()
}

#[test]
fn requests_several_microtask_hops_apart_share_one_transaction() {
    let (out, _) = run(
        "var tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s');
         var p = function (r) { return new Promise(function (ok) { r.onsuccess = function () { ok(r.result) } }) };
         tx.oncomplete = function () { out.push('complete') };
         (async function () {
           await p(s.put(1, 'a')); await 0; await Promise.resolve(); await null;
           await p(s.put(2, 'b')); await Promise.resolve().then(function () {}).then(function () {});
           out.push('got ' + await p(s.get('a')) + await p(s.get('b')));
         })().catch(function (e) { out.push('err ' + e.name) });",
        1.0,
    );
    assert_eq!(out, "got 12|complete");
}

#[test]
fn a_chain_of_transactions_runs_in_order_and_ends_with_the_events_in_order() {
    let (out, _) = run(
        "var i = 0; (function f() {
           if (i >= 20) { out.push('end'); return }
           var n = i++, tx = db.transaction('s', 'readwrite');
           tx.objectStore('s').put(n, n).onsuccess = function () { out.push('s' + n) };
           tx.oncomplete = function () { out.push('c' + n); f() };
         })();",
        1.0,
    );
    let want: Vec<String> = (0..20).map(|n| format!("s{n}|c{n}")).collect();
    assert_eq!(out, format!("{}|end", want.join("|")));
}

#[test]
fn the_chain_needs_no_timer_wait() {
    // 30 transactions in a row. Each used to wait for a nested timer (4 ms). The virtual clock moves 1 ms for each pump.
    let (out, _) = run(
        "var i = 0, t0 = performance.now(); (function f() {
           if (i++ >= 30) { out.push('end ' + Math.round(performance.now() - t0)); return }
           var tx = db.transaction('s', 'readwrite'); tx.objectStore('s').put(i, i); tx.oncomplete = f;
         })();",
        1.0,
    );
    let ms: f64 = out.strip_prefix("end ").unwrap_or_else(|| panic!("{out}")).parse().unwrap();
    assert!(ms <= 3.0, "the chain took {ms} ms of virtual time");
}

#[test]
fn overlapping_scopes_keep_their_order_and_disjoint_readonly_ones_run_at_once() {
    let (out, _) = run(
        "var a = db.transaction('s', 'readwrite'), b = db.transaction('s', 'readwrite'), c = db.transaction('t', 'readonly');
         a.objectStore('s').put(1, 'k').onsuccess = function () { out.push('a put') };
         b.objectStore('s').get('k').onsuccess = function (e) { out.push('b saw ' + e.target.result) };
         c.objectStore('t').count().onsuccess = function () { out.push('c count') };
         a.oncomplete = function () { out.push('a done') }; b.oncomplete = function () { out.push('b done') }; c.oncomplete = function () { out.push('c done') };",
        1.0,
    );
    // `c` runs beside `a` and `b`: only the order of `a` and `b` is fixed.
    let ab: Vec<&str> = out.split('|').filter(|e| !e.starts_with("c ")).collect();
    assert_eq!(ab, ["a put", "a done", "b saw 1", "b done"]);
    assert!(out.contains("c count") && out.contains("c done"), "{out}");
}

#[test]
fn an_abort_while_the_transaction_waits_to_commit_gives_abort_and_no_complete() {
    let (out, _) = run(
        "var tx = db.transaction('s', 'readwrite');
         tx.objectStore('s').put(1, 'k').onsuccess = function () { Promise.resolve().then(function () { tx.abort() }) };
         tx.oncomplete = function () { out.push('complete') }; tx.onabort = function () { out.push('abort') };
         var t2 = db.transaction('s'); t2.objectStore('s').get('k').onsuccess = function (e) { out.push('t2 ' + e.target.result) };",
        1.0,
    );
    let mut got: Vec<&str> = out.split('|').collect();
    got.sort();
    assert_eq!(got, ["abort", "t2 undefined"]);
}

#[test]
fn complete_fires_once_after_all_success_events() {
    let (out, _) = run(
        "var tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s');
         for (var i = 0; i < 200; i++) s.put(i, i).onsuccess = function () { out.push('s') };
         tx.oncomplete = function () { out.push('complete') };
         tx.addEventListener('complete', function () { out.push('complete2') });",
        1.0,
    );
    let mut want = vec!["s"; 200];
    want.extend(["complete", "complete2"]);
    assert_eq!(out, want.join("|"));
}

#[test]
fn a_version_change_completes_before_the_open_request_succeeds() {
    let (out, _) = run(
        "db.close(); var r2 = indexedDB.open('c', 2);
         r2.onupgradeneeded = function () { out.push('up'); r2.result.createObjectStore('u'); r2.transaction.oncomplete = function () { out.push('vc done') } };
         r2.onsuccess = function () { out.push('open ' + r2.result.version) };",
        1.0,
    );
    assert_eq!(out, "up|vc done|open 2");
}

#[test]
fn a_request_from_a_task_queued_before_the_transaction_went_idle() {
    // Page timers and messages that were queued before the last request ended. Record who still reaches the transaction.
    let (out, _) = run(
        "var tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s'), mc = new MessageChannel();
         mc.port1.onmessage = function () { try { s.put(3, 'm'); out.push('msg ok') } catch (e) { out.push('msg ' + e.name) } };
         s.put(1, 'a').onsuccess = function () {
           setTimeout(function () { try { s.put(2, 'x'); out.push('timer ok') } catch (e) { out.push('timer ' + e.name) } }, 0);
           mc.port2.postMessage(0);
         };
         tx.oncomplete = function () { out.push('complete') };",
        1.0,
    );
    println!("{out}");
    assert_eq!(out, "timer ok|msg ok|complete");
}

#[test]
fn a_request_after_the_commit_throws() {
    let (out, _) = run(
        "var tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s');
         s.put(1, 'a'); tx.oncomplete = function () { try { s.put(2, 'b') } catch (e) { out.push(e.name) } };",
        1.0,
    );
    assert_eq!(out, "TransactionInactiveError");
}

#[test]
fn a_chain_of_commits_with_a_profile_survives_a_restart() {
    use crate::browser_idb_worker_tests::{dir, page};
    let d = dir("commit-chain");
    let write = "<script>var done = ''; var r = indexedDB.open('d', 1); r.onupgradeneeded = function () { r.result.createObjectStore('s') };
      r.onsuccess = function () { var db = r.result, i = 0; (function f() {
        if (i >= 300) { db.close(); done = 'wrote'; return }
        var tx = db.transaction('s', 'readwrite'); tx.objectStore('s').put(i, i++); tx.oncomplete = f })() }</script>";
    assert_eq!(page(write, false, Some(&d)), "wrote");
    let read = "<script>var done = ''; var r = indexedDB.open('d'); r.onsuccess = function () {
      r.result.transaction('s').objectStore('s').count().onsuccess = function (e) { done = 'rows ' + e.target.result } }</script>";
    assert_eq!(page(read, false, Some(&d)), "rows 300");
    let _ = std::fs::remove_dir_all(d);
}
