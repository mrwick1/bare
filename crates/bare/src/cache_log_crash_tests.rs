//! The Cache API log (`cache_log.rs`) at every point where the machine can stop. A scenario runs with a hook that sees each file
//! operation and takes a copy of the profile folder before it. Each copy is a stop between two operations. For each write the tests
//! also make the stops inside it: cut at a byte, zeros instead of the lost bytes, and one flipped byte. Each stop must open, and hold
//! the state before or after the flush that it cut, and the log must take a new write after it. Then each operation fails in turn.

use crate::browser_navigation_storage::WebStorage;
use crate::cache_log::hook;
use crate::cache_store::CacheEntry;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const A: &str = "https://a.test";
const B: &str = "https://b.test";

type State = Vec<(String, Vec<CacheEntry>)>;
type Both = [State; 2];
type Snap = BTreeMap<String, Vec<u8>>;
type Step = Box<dyn Fn(&WebStorage)>;

fn dir(name: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!("bare-cache-crash-{}-{}-{name}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn entry(url: &str, body: &[u8]) -> CacheEntry {
    CacheEntry { url: url.into(), vary: vec![], status: 200, status_text: "OK".into(), headers: vec![("x".into(), "y".into())], body: body.into(), resp_url: String::new() }
}

fn put(s: &WebStorage, o: &str, cache: &str, e: CacheEntry) {
    s.caches().open(o, cache);
    assert!(s.caches().put(o, cache, &[], e));
}

fn dump(s: &WebStorage, o: &str) -> State {
    let names = s.caches().names(o);
    names.into_iter().map(|n| { let e = s.caches().find(o, Some(&n), None, false); (n, e) }).collect()
}

fn both(s: &WebStorage) -> Both {
    [dump(s, A), dump(s, B)]
}

fn store(d: &Path) -> WebStorage {
    let s = WebStorage::default();
    s.parts().use_caches_disk(d);
    s
}

fn snap(d: &Path) -> Snap {
    fn walk(root: &Path, p: &Path, out: &mut Snap) {
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                walk(root, &e.path(), out);
            } else {
                out.insert(e.path().strip_prefix(root).unwrap().to_string_lossy().into(), std::fs::read(e.path()).unwrap());
            }
        }
    }
    let mut out = Snap::new();
    walk(d, d, &mut out);
    out
}

fn restore(s: &Snap, to: &Path) {
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).unwrap();
    for (k, v) in s {
        let p = to.join(k);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, v).unwrap();
    }
}

/// One scenario: the files before it, the state they hold, and the steps. Each step changes the caches; a flush follows it.
struct Scenario {
    name: &'static str,
    setup: Box<dyn Fn(&Path)>,
    start: Both,
    steps: Vec<Step>,
}

/// What a run gives: a copy of the folder before each operation (and one at the end), the step of each operation, and the state after
/// each step (`states[0]` is the start).
struct Run {
    ops: Vec<(String, Snap, usize)>,
    end: Snap,
    states: Vec<Both>,
}

fn record(sc: &Scenario) -> Run {
    let d = dir(sc.name);
    std::fs::create_dir_all(&d).unwrap();
    (sc.setup)(&d);
    let log: Rc<RefCell<Vec<(String, Snap, usize)>>> = Rc::default();
    let cur = Rc::new(Cell::new(1));
    let (l, c, dd) = (log.clone(), cur.clone(), d.clone());
    hook::set(Some(Box::new(move |op, p| {
        l.borrow_mut().push((format!("{op} {}", p.file_name().unwrap().to_string_lossy()), snap(&dd), c.get()));
        Ok(())
    })));
    let s = store(&d);
    let mut states = vec![sc.start.clone()];
    for (i, step) in sc.steps.iter().enumerate() {
        cur.set(i + 1);
        step(&s);
        s.caches().flush(false).unwrap();
        states.push(both(&s));
    }
    hook::set(None);
    drop(s);
    let end = snap(&d);
    let _ = std::fs::remove_dir_all(&d);
    let ops = log.take();
    Run { ops, end, states }
}

/// The places of a region to try: all of a small one, the ends and some between of a large one.
fn picks(a: usize, b: usize) -> Vec<usize> {
    let n = b - a;
    if n <= 500 {
        return (a..b).collect();
    }
    let mut v: Vec<usize> = (a..a + 30).chain(b - 30..b).chain((0..10).map(|i| a + 30 + i * (n - 60) / 10)).collect();
    v.dedup();
    v
}

/// Each origin has its own log, so each origin holds its state before or its state after the flush that was cut.
fn each_origin_before_or_after(got: &Both, allowed: &[&Both]) -> bool {
    (0..2).all(|i| allowed.iter().any(|a| a[i] == got[i]))
}

fn show(b: &Both) -> String {
    format!("{:?}", b.iter().map(|s| s.iter().map(|c| (c.0.clone(), c.1.iter().map(|e| (e.url.clone(), e.body.len())).collect::<Vec<_>>())).collect::<Vec<_>>()).collect::<Vec<_>>())
}

/// A stop must open, and then take a new write and give it back with the rest. An origin that is not in an allowed state is only good
/// when it is refused (a damaged log: the origin is empty in memory and the files are as they were); `refused` counts those.
fn check(files: &Snap, work: &Path, allowed: &[&Both], label: &str, flip: bool, refused: &mut u32) {
    restore(files, work);
    let s = store(work);
    let got = both(&s);
    drop(s);
    let after = snap(work);
    if !each_origin_before_or_after(&got, allowed) {
        let logs_as_they_were = files.iter().filter(|(k, _)| k.ends_with(".log")).all(|(k, v)| after.get(k) == Some(v));
        let refused_only = (0..2).all(|i| allowed.iter().any(|a| a[i] == got[i]) || got[i].is_empty());
        assert!(refused_only && logs_as_they_were, "{label}: the state is neither the one before nor the one after\n got: {}\n", show(&got));
        *refused += 1;
        return;
    }
    restore(files, work);
    let s = store(work);
    put(&s, A, "after-stop", entry("https://a.test/after", b"later"));
    s.caches().flush(true).unwrap_or_else(|e| panic!("{label}: the write after the stop failed: {e}"));
    drop(s);
    let again = store(work);
    let mut want = got.clone();
    want[0].push(("after-stop".into(), vec![entry("https://a.test/after", b"later")]));
    if flip && both(&again) != want {
        // A flipped byte that damages the head: the origin is refused, the write stays in memory and the file is not touched.
        let now = snap(work);
        assert!(files.iter().filter(|(k, _)| k.ends_with(".log")).all(|(k, v)| now.get(k) == Some(v)), "{label}: a refused log was changed");
        *refused += 1;
        return;
    }
    assert_eq!(both(&again), want, "{label}: the write after the stop is not kept");
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Cut,
    Zeros,
    Flip,
}

fn variants(before: &Snap, after: &Snap) -> Vec<(String, Snap, Kind)> {
    let mut out = Vec::new();
    for (f, new) in after {
        if f.ends_with(".tmp") {
            continue;
        }
        let old = before.get(f).map(|v| v.as_slice()).unwrap_or(&[]);
        if !new.starts_with(old) || new.len() == old.len() {
            continue;
        }
        let mut put = |kind: Kind, k: usize, bytes: Vec<u8>| {
            let mut s = after.clone();
            s.insert(f.clone(), bytes);
            let name = match kind {
                Kind::Cut => "cut",
                Kind::Zeros => "zeros",
                Kind::Flip => "flip",
            };
            out.push((format!("{name} at {k} of {f}"), s, kind));
        };
        for k in picks(old.len(), new.len()) {
            put(Kind::Cut, k, new[..k].to_vec());
            let mut z = new.clone();
            z[k..].fill(0);
            put(Kind::Zeros, k, z);
            let mut x = new.clone();
            x[k] ^= 0x55;
            put(Kind::Flip, k, x);
        }
    }
    out
}

/// The writes of one append: from the first `write` to the `sync_data` at `i`, as the folder before and the folder at the sync. Any
/// part of that region can be lost or wrong after a stop, also an early part while a later part is there (the disk writes in any order).
fn appends(ops: &[(String, Snap, usize)]) -> Vec<(usize, &Snap, &Snap)> {
    let mut out = Vec::new();
    for (i, o) in ops.iter().enumerate().filter(|o| o.1 .0.starts_with("sync_data")) {
        let first = (0..i).rev().take_while(|&k| ops[k].0.starts_with("write")).last();
        if let Some(k) = first {
            out.push((i, &ops[k].1, &o.1));
        }
    }
    out
}

/// Every stop of the scenario must be good. Gives the number of stops, and how many flipped bytes made a refused origin.
fn crash_points(sc: &Scenario) -> (u32, u32) {
    let run = record(sc);
    let work = dir(&format!("{}-work", sc.name));
    let (mut n, mut refused) = (0, 0);
    for (i, (op, before, step)) in run.ops.iter().enumerate() {
        let allowed = [&run.states[step - 1], &run.states[*step]];
        // The stop before the operation.
        let mut none = 0;
        check(before, &work, &allowed, &format!("{} step {step} before op {i} ({op})", sc.name), false, &mut none);
        assert_eq!(none, 0, "a stop between operations must not refuse an origin: {op}");
        n += 1;
    }
    for (i, before, after) in appends(&run.ops) {
        let (op, step) = (&run.ops[i].0, run.ops[i].2);
        let allowed = [&run.states[step - 1], &run.states[step]];
        for (label, files, kind) in variants(before, after) {
            let mut r = 0;
            check(&files, &work, &allowed, &format!("{} step {step} write before op {i} ({op}): {label}", sc.name), kind == Kind::Flip, &mut r);
            assert!(r == 0 || kind == Kind::Flip, "{label}: only a flipped byte may refuse an origin");
            refused += r;
            n += 1;
        }
    }
    let last = run.states.len() - 1;
    let mut none = 0;
    check(&run.end, &work, &[&run.states[last]], &format!("{} end", sc.name), false, &mut none);
    assert_eq!(none, 0);
    let _ = std::fs::remove_dir_all(&work);
    (n + 1, refused)
}

fn big(n: usize, tag: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(tag)).collect()
}

fn steps() -> Vec<Step> {
    vec![
        Box::new(|s| {
            put(s, A, "c1", entry("https://a.test/1", &[1; 100]));
            put(s, B, "b", entry("https://b.test/1", b"bee"));
        }),
        Box::new(|s| {
            put(s, A, "c1", entry("https://a.test/1", b"replaced"));
            put(s, A, "c2", entry("https://a.test/2", &[2; 50]));
        }),
        Box::new(|s| {
            let q = crate::cache_store::Query { url: "https://a.test/1", method: "GET", headers: &[], ignore_search: false, ignore_method: false, ignore_vary: false };
            assert!(s.caches().delete_entries(A, "c1", &q));
        }),
        Box::new(|s| {
            assert!(s.caches().delete(A, "c2"));
            s.caches().open(A, "c3");
        }),
        // Four puts of one URL: the log is more than twice the live bytes and over 2 MiB, so a flush compacts it.
        Box::new(|s| put(s, A, "c3", entry("https://a.test/big", &big(600_000, 1)))),
        Box::new(|s| put(s, A, "c3", entry("https://a.test/big", &big(600_000, 2)))),
        Box::new(|s| put(s, A, "c3", entry("https://a.test/big", &big(600_000, 3)))),
        Box::new(|s| put(s, A, "c3", entry("https://a.test/big", &big(600_000, 4)))),
        Box::new(|s| put(s, A, "c3", entry("https://a.test/small", b"after the compaction"))),
    ]
}

fn log_scenario() -> Scenario {
    Scenario { name: "log", setup: Box::new(|_| ()), start: [Vec::new(), Vec::new()], steps: steps() }
}

#[test]
fn every_stop_of_puts_deletes_and_a_compaction_opens_with_the_state_before_or_after() {
    let (n, refused) = crash_points(&log_scenario());
    eprintln!("crash points: {n}, refused after a flipped byte: {refused}");
    assert!(n > 1000);
}

#[test]
fn the_scenario_does_compact() {
    let run = record(&log_scenario());
    assert!(run.ops.iter().any(|o| o.0.starts_with("rename")), "no compaction in the scenario");
    assert!(run.ops.iter().any(|o| o.0.starts_with("create ")));
    assert!(run.ops.iter().any(|o| o.0.starts_with("sync_dir")));
}

fn old_start() -> Both {
    let want = |o: &str| -> State {
        match o {
            A => vec![("v1".into(), vec![entry("https://a.test/1", b"one"), entry("https://a.test/2", &[7; 300])]), ("v2".into(), vec![])],
            _ => vec![("b".into(), vec![entry("https://b.test/1", b"")])],
        }
    };
    [want(A), want(B)]
}

fn old_bytes() -> Vec<u8> {
    fn s(out: &mut Vec<u8>, v: &str) {
        out.extend((v.len() as u32).to_le_bytes());
        out.extend(v.as_bytes());
    }
    let list = [(A, "v1", vec![entry("https://a.test/1", b"one"), entry("https://a.test/2", &[7; 300])]), (A, "v2", vec![]), (B, "b", vec![entry("https://b.test/1", b"")])];
    let mut out = b"barecs01".to_vec();
    out.extend((list.len() as u32).to_le_bytes());
    for (o, n, es) in &list {
        s(&mut out, o);
        s(&mut out, n);
        out.extend((es.len() as u32).to_le_bytes());
        for e in es {
            s(&mut out, &e.url);
            out.extend(0u32.to_le_bytes());
            out.extend(e.status.to_le_bytes());
            s(&mut out, &e.status_text);
            out.extend(1u32.to_le_bytes());
            s(&mut out, "x");
            s(&mut out, "y");
            out.extend((e.body.len() as u32).to_le_bytes());
            out.extend(&*e.body);
            s(&mut out, &e.resp_url);
        }
    }
    out.extend(crc32fast::hash(&out).to_le_bytes());
    out
}

#[test]
fn every_stop_of_the_upgrade_of_caches_bin_opens_with_the_old_caches_and_keeps_them() {
    let sc = Scenario {
        name: "upgrade",
        setup: Box::new(|d| std::fs::write(d.join("caches.bin"), old_bytes()).unwrap()),
        start: old_start(),
        steps: vec![
            Box::new(|s| put(s, A, "v2", entry("https://a.test/3", b"new"))),
            Box::new(|s| put(s, B, "b", entry("https://b.test/2", b"newer"))),
        ],
    };
    // The old file must be read as it was written: the check above would hide a parse that drops entries.
    let (n, refused) = crash_points(&sc);
    eprintln!("upgrade crash points: {n}, refused: {refused}");
    assert!(n > 50);
}

/// A scenario in which the hook fails operation `n` (counted from 0) once. Gives whether it was reached.
fn fail_at(n: usize, sc: &Scenario, run: &Run) -> bool {
    let d = dir(&format!("{}-fail{n}", sc.name));
    std::fs::create_dir_all(&d).unwrap();
    (sc.setup)(&d);
    let count = Rc::new(Cell::new(0usize));
    let (on, in_flush, outside) = (Rc::new(Cell::new(true)), Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
    let (c, o, f, out) = (count.clone(), on.clone(), in_flush.clone(), outside.clone());
    hook::set(Some(Box::new(move |_, _| {
        if !o.get() {
            return Ok(());
        }
        c.set(c.get() + 1);
        if c.get() - 1 == n {
            out.set(!f.get());
            Err(io::Error::other("injected"))
        } else {
            Ok(())
        }
    })));
    let s = store(&d);
    // The disk, read in a copy and with the hook off.
    let disk = |tag: &str| {
        on.set(false);
        let w = dir(&format!("{}-failcopy{n}-{tag}", sc.name));
        restore(&snap(&d), &w);
        let got = both(&store(&w));
        let _ = std::fs::remove_dir_all(&w);
        on.set(true);
        got
    };
    for (i, step) in sc.steps.iter().enumerate() {
        step(&s);
        in_flush.set(true);
        let r = s.caches().flush(false);
        in_flush.set(false);
        let (before, after) = (&run.states[i], &run.states[i + 1]);
        let on_disk = disk("step");
        if outside.get() {
            // The upgrade failed: this session keeps the caches in memory, and the old file stays as it was.
            assert!(r.is_ok());
            assert_eq!(on_disk, run.states[0], "{} fail op {n}: the old caches are not as they were", sc.name);
        } else {
            // After a flush that failed the disk holds the state before it, after one that went through the state after it. A compaction
            // that failed is not an error: the state is the one after.
            assert!(each_origin_before_or_after(&on_disk, &[before, after]), "{} fail op {n} step {}: the disk holds neither state", sc.name, i + 1);
            if r.is_ok() {
                assert_eq!(on_disk, *after, "{} fail op {n} step {}: the flush went through but the disk is behind", sc.name, i + 1);
            }
        }
        // The memory holds the new state (not the old caches when the upgrade failed), and a new try writes it.
        if !outside.get() {
            assert_eq!(both(&s), *after);
        }
        if r.is_err() {
            hook::set(None);
            s.caches().flush(false).unwrap_or_else(|e| panic!("{} fail op {n}: the try after the failure failed: {e}", sc.name));
        }
    }
    hook::set(None);
    drop(s);
    let end = both(&store(&d));
    let want = if outside.get() { &run.states[0] } else { run.states.last().unwrap() };
    assert_eq!(end, *want, "{} fail op {n}: the end state is wrong", sc.name);
    let _ = std::fs::remove_dir_all(&d);
    count.get() > n
}

fn every_failure(sc: Scenario) {
    let run = record(&sc);
    let mut reached = 0;
    for n in 0..run.ops.len() {
        reached += fail_at(n, &sc, &run) as usize;
    }
    // The failing run does the same operations up to the failure, so each of them was reached.
    assert_eq!(reached, run.ops.len());
}

#[test]
fn each_failing_file_operation_gives_an_error_or_goes_on_in_memory_and_loses_nothing() {
    every_failure(log_scenario());
}

#[test]
fn each_failing_file_operation_of_the_upgrade_loses_nothing() {
    every_failure(Scenario {
        name: "upgrade-fail",
        setup: Box::new(|d| std::fs::write(d.join("caches.bin"), old_bytes()).unwrap()),
        start: old_start(),
        steps: vec![Box::new(|s| put(s, A, "v2", entry("https://a.test/3", b"new"))), Box::new(|s| put(s, B, "b", entry("https://b.test/2", b"newer")))],
    });
}
