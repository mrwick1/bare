//! IndexedDB rows that are in the profile log are read from the log (`browser_idb_log.rs`): the store keeps where the record is,
//! not the record. Reads, cursors, overwrites, deletes, aborts and snapshots after a reopen give the same data, and the quota count
//! is the same.

use crate::browser::*;
use crate::browser_navigation::WebStorage;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::profile::{Profile, Saver};
use bare_html::tree;
use std::path::{Path, PathBuf};

const ORIGIN: &str = "https://web.example";

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bare-idb-rows-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// What a step of a session gives: `out.join('|')`, then the bytes of the values that the store of the origin keeps in memory
/// and the quota count.
type Step = (String, usize, usize);

/// A process that opens the profile in `d` and runs each script of `srcs` with its requests. The logs are written after each
/// script (a `Saver` tick). The page, the storage and the profile end at return, as at a close.
fn session(d: &Path, srcs: &[&str]) -> Vec<Step> {
    let (d, srcs): (PathBuf, Vec<String>) = (d.to_path_buf(), srcs.iter().map(|s| s.to_string()).collect());
    big(move || {
        let profile = Profile::open(&d).unwrap();
        let store = profile.storage().unwrap();
        let saver = Saver::new(profile, store.clone());
        let mut b = Browser::new(tree::parse("<body></body>"), BrowserLimits::default(), EvalLimits { max_steps: 200_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
        b.use_virtual_clock_at(1000.0).unwrap();
        b.set_document_url("https://web.example/").unwrap();
        b.attach_storage(store.clone());
        let mut steps = Vec::new();
        for src in srcs {
            let got = match b.run_script(&format!("var out = [];\n{src}")) {
                Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
                Err(e) => format!("other:{e:?}"),
                Ok(_) => {
                    for _ in 0..20 {
                        b.drain().unwrap();
                        b.advance_time(100.0, 10_000).unwrap();
                    }
                    let v = b.run_script("out.join('|')").unwrap();
                    b.it.display(v)
                }
            };
            store.flush_idb(false);
            let (mem, quota) = store.idb(ORIGIN).lock().unwrap().sizes();
            steps.push((got, mem, quota));
        }
        drop(b);
        drop(saver);
        steps
    })
}

/// Open database `d` version 1 with store `s` and index `n` on `n`, and run `body` with `db` in `onsuccess`.
fn open(body: &str) -> String {
    format!(
        "var r = indexedDB.open('d', 1);
         r.onupgradeneeded = function () {{ r.result.createObjectStore('s').createIndex('n', 'n') }};
         r.onsuccess = function () {{ var db = r.result; {body} }};"
    )
}

/// Put 200 rows `{ n: i, t: 'v' + i }` at keys 0..200, and a `Blob` row at 'blob'.
fn fill() -> String {
    open(
        "var tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s');
         for (var i = 0; i < 200; i++) s.put({ n: i, t: 'v' + i }, i);
         s.put({ n: -1, b: new Blob(['blob!'], { type: 'text/x' }) }, 'blob');
         tx.oncomplete = function () { out.push('ok') };",
    )
}

/// Walk all rows with a cursor: the sum of `n` and the count.
const WALK: &str = "var sum = 0, c = 0;
  db.transaction('s').objectStore('s').openCursor().onsuccess = function (e) {
    var cur = e.target.result;
    if (cur) { sum += cur.value.n; c++; cur.continue(); } else out.push(sum + '/' + c);
  };";

#[test]
fn rows_of_the_log_read_back_after_a_reopen() {
    let d = dir("reopen");
    let first = session(&d, &[&fill()]);
    assert_eq!(first[0].0, "ok");
    let get = open(&format!(
        "var s = db.transaction('s').objectStore('s');
         s.get(7).onsuccess = function (e) {{ out.push(e.target.result.t) }};
         s.index('n').get(150).onsuccess = function (e) {{ out.push(e.target.result.t) }};
         s.getAll(IDBKeyRange.bound(10, 12)).onsuccess = function (e) {{ out.push(e.target.result.map(function (v) {{ return v.t }}).join()) }};
         s.get('blob').onsuccess = function (e) {{ var b = e.target.result.b; b.text().then(function (t) {{ out.push(b.type + ':' + t) }}) }};
         {WALK}"
    ));
    let again = session(&d, &[&get, &get]);
    assert_eq!(again[0].0, "v7|v150|v10,v11,v12|text/x:blob!|19899/201");
    // A record is not kept after a read.
    assert_eq!(again[1].0, again[0].0);
    // The quota count is the same as when the rows were written.
    assert_eq!(again[0].2, first[0].2);
    // A new index over the rows of the log.
    let up = "var r = indexedDB.open('d', 2);
      r.onupgradeneeded = function () { r.transaction.objectStore('s').createIndex('t', 't') };
      r.onsuccess = function () { r.result.transaction('s').objectStore('s').index('t').getKey('v42').onsuccess = function (e) { out.push(e.target.result) } };";
    assert_eq!(session(&d, &[up])[0].0, "42");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn an_overwrite_and_a_delete_after_a_reopen_stay() {
    let d = dir("overwrite");
    assert_eq!(session(&d, &[&fill()])[0].0, "ok");
    let change = open(
        "var tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s');
         s.put({ n: 1000, t: 'new' }, 5);
         s.delete(6);
         s.delete(IDBKeyRange.bound(100, 199));
         tx.oncomplete = function () { out.push('ok') };",
    );
    let read = open(&format!(
        "var s = db.transaction('s').objectStore('s');
         s.get(5).onsuccess = function (e) {{ out.push(e.target.result.t) }};
         s.get(6).onsuccess = function (e) {{ out.push(e.target.result) }};
         s.index('n').getKey(5).onsuccess = function (e) {{ out.push(e.target.result) }};
         {WALK}"
    ));
    let a = session(&d, &[&change, &read]);
    let want = "new|||5938/100";
    assert_eq!((a[0].0.as_str(), a[1].0.as_str()), ("ok", want));
    let b = session(&d, &[&read]);
    assert_eq!(b[0].0, want);
    assert_eq!(b[0].2, a[1].2);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn an_abort_restores_a_row_of_the_log() {
    let d = dir("abort");
    assert_eq!(session(&d, &[&fill()])[0].0, "ok");
    let abort = open(
        "var tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s');
         s.put({ n: 1000, t: 'new' }, 5);
         s.delete(6);
         s.clear();
         tx.onabort = function () {
           var s = db.transaction('s').objectStore('s');
           s.get(5).onsuccess = function (e) { out.push(e.target.result.t) };
           s.get(6).onsuccess = function (e) { out.push(e.target.result.t) };
           s.index('n').getKey(1000).onsuccess = function (e) { out.push(e.target.result) };
           s.count().onsuccess = function (e) { out.push(e.target.result) };
         };
         s.count().onsuccess = function () { tx.abort() };",
    );
    let a = session(&d, &[&abort]);
    assert_eq!(a[0].0, "v5|v6||201");
    let b = session(&d, &[&open(WALK)]);
    assert_eq!(b[0].0, "19899/201");
    assert_eq!(b[0].2, a[0].2);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn rows_read_right_after_a_snapshot() {
    let d = dir("snapshot");
    assert_eq!(session(&d, &[&fill()])[0].0, "ok");
    let log = || std::fs::read_dir(d.join("idb")).unwrap().map(|e| std::fs::metadata(e.unwrap().path()).unwrap().len()).sum::<u64>();
    // 300 commits of 1 KiB to one key: the log grows past twice the live data, and the next write makes a snapshot.
    let churn = open(
        "var big = 'x'.repeat(1000), i = 0;
         (function next() {
           var tx = db.transaction('s', 'readwrite');
           tx.objectStore('s').put({ n: 0, t: big + i }, 'churn');
           tx.oncomplete = function () { if (++i < 300) next(); else out.push('ok') };
         })();",
    );
    let read = open(&format!(
        "var s = db.transaction('s').objectStore('s');
         s.get(199).onsuccess = function (e) {{ out.push(e.target.result.t) }};
         s.get('churn').onsuccess = function (e) {{ out.push(e.target.result.t.slice(1000)) }};
         s.get('blob').onsuccess = function (e) {{ e.target.result.b.text().then(function (t) {{ out.push(t) }}) }};
         {WALK}"
    ));
    let before = log();
    let a = session(&d, &[&churn, &read]);
    assert!(log() < before + (16 << 10), "no snapshot: {} bytes, {before} before", log());
    let want = "v199|299|blob!|19899/202";
    assert_eq!((a[0].0.as_str(), a[1].0.as_str()), ("ok", want));
    let b = session(&d, &[&read]);
    assert_eq!(b[0].0, want);
    assert_eq!(b[0].2, a[1].2);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn ten_mib_of_rows_keep_under_one_mib_in_memory() {
    let d = dir("size");
    // 160 rows of 64 KiB.
    let put = open(
        "var big = 'x'.repeat(65536), tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s');
         for (var i = 0; i < 160; i++) s.put({ n: i, t: big + i }, i);
         tx.oncomplete = function () { out.push('ok') };",
    );
    let a = session(&d, &[&put]);
    assert_eq!(a[0].0, "ok");
    assert!(a[0].2 > 10 << 20, "quota count {}", a[0].2);
    // The rows of a commit go to the log at the write of the log.
    assert!(a[0].1 < 1 << 20, "{} bytes of values in memory after the write of the log", a[0].1);
    let read = open(
        "db.transaction('s').objectStore('s').get(159).onsuccess = function (e) { out.push(e.target.result.t.slice(65536)) };",
    );
    let b = session(&d, &[&read]);
    assert_eq!(b[0].0, "159");
    assert!(b[0].1 < 1 << 20, "{} bytes of values in memory after a reopen", b[0].1);
    assert_eq!(b[0].2, a[0].2);
    let _ = std::fs::remove_dir_all(d);
}
