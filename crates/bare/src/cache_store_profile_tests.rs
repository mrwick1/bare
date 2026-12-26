//! The Cache API of a profile on disk (`cache_store.rs`, `cache_log.rs`, `profile.rs`): what a reopened profile gives back, two sessions
//! on one profile, a file cut or damaged, the upgrade of an old `caches.bin`, the compaction, and the bytes that a put writes.
//! The tests of the first group give the same results with the old `caches.bin` code; the others check the log.

use crate::browser_navigation_storage::WebStorage;
use crate::cache_store::CacheEntry;
use crate::profile::{Profile, Saver};
use std::path::{Path, PathBuf};

const A: &str = "https://a.test";
const B: &str = "https://b.test";

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bare-cache-profile-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn entry(url: &str, body: &[u8]) -> CacheEntry {
    CacheEntry { url: url.into(), vary: vec![], status: 200, status_text: "OK".into(), headers: vec![("content-type".into(), "text/plain".into())], body: body.into(), resp_url: String::new() }
}

fn put(s: &WebStorage, o: &str, cache: &str, e: CacheEntry) {
    s.caches().open(o, cache);
    assert!(s.caches().put(o, cache, &[], e));
}

/// The caches of `o` with their entries, in order, bodies included.
fn dump(s: &WebStorage, o: &str) -> Vec<(String, Vec<CacheEntry>)> {
    let names = s.caches().names(o);
    names.into_iter().map(|n| { let e = s.caches().find(o, Some(&n), None, false); (n, e) }).collect()
}

/// Open the profile, run `f`, close it (the last flush runs).
fn session<T>(d: &Path, f: impl FnOnce(&WebStorage) -> T) -> T {
    let p = Profile::open(d).unwrap();
    let s = p.storage().unwrap();
    let saver = Saver::new(p, s.clone());
    let out = f(&s);
    drop(saver);
    drop(s);
    out
}

fn on_disk(d: &Path, o: &str) -> Vec<(String, Vec<CacheEntry>)> {
    session(d, |s| dump(s, o))
}

/// The file of the log of origin `o` in profile `d`.
fn log_of(d: &Path, o: &str) -> PathBuf {
    std::fs::read_dir(d.join("caches")).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "log") && std::fs::read(p).unwrap().windows(o.len()).any(|w| w == o.as_bytes())).unwrap_or_else(|| panic!("no log for {o}"))
}

fn size(d: &Path) -> u64 {
    fn walk(p: &Path) -> u64 {
        std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| if e.path().is_dir() { walk(&e.path()) } else { e.metadata().map_or(0, |m| m.len()) }).sum()
    }
    walk(d)
}

fn copy_dir(from: &Path, to: &Path) {
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let t = to.join(e.file_name());
        if e.path().is_dir() { copy_dir(&e.path(), &t) } else { std::fs::copy(e.path(), t).unwrap(); }
    }
}

fn binary() -> Vec<u8> {
    (0..=255u8).chain(0..=255u8).collect()
}

#[test]
fn names_headers_bodies_vary_and_empty_bodies_survive_a_reopen() {
    let d = dir("round");
    let mut full = entry("https://a.test/x?q=1", &binary());
    full.vary = vec![("accept-language".into(), "en".into())];
    full.headers = vec![("vary".into(), "Accept-Language".into()), ("x-k".into(), "v\u{e9}:1".into()), ("x-k".into(), "2".into())];
    full.status = 201;
    full.status_text = "Made \u{1f600}".into();
    full.resp_url = "https://a.test/final".into();
    let want = session(&d, |s| {
        put(s, A, "v1 \u{e9}", full.clone());
        put(s, A, "v1 \u{e9}", entry("https://a.test/empty", b""));
        put(s, A, "second", entry("https://a.test/y", b"yy"));
        s.caches().open(A, "none");
        put(s, B, "other", entry("https://b.test/z", b"zz"));
        dump(s, A)
    });
    assert_eq!(want.len(), 3);
    assert_eq!(on_disk(&d, A), want);
    assert_eq!(on_disk(&d, A)[0].1[0], full);
    assert_eq!(on_disk(&d, B).len(), 1);
    assert!(on_disk(&d, "https://c.test").is_empty());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_order_of_keys_replace_and_delete_hold_after_each_step() {
    let d = dir("steps");
    let mut want: Vec<(String, Vec<CacheEntry>)> = Vec::new();
    let steps: Vec<Box<dyn Fn(&WebStorage)>> = vec![
        Box::new(|s| { put(s, A, "c1", entry("https://a.test/1", b"one")); put(s, A, "c1", entry("https://a.test/2", b"two")); put(s, A, "c2", entry("https://a.test/1", b"other")); }),
        // A put of a known URL replaces the entry and moves it to the end.
        Box::new(|s| put(s, A, "c1", entry("https://a.test/1", b"one again"))),
        Box::new(|s| {
            let q = crate::cache_store::Query { url: "https://a.test/2", method: "GET", headers: &[], ignore_search: false, ignore_method: false, ignore_vary: false };
            assert!(s.caches().delete_entries(A, "c1", &q));
        }),
        Box::new(|s| { assert!(s.caches().delete(A, "c2")); s.caches().open(A, "c3"); }),
        Box::new(|s| put(s, A, "c3", entry("https://a.test/3", &binary()))),
    ];
    for (i, step) in steps.iter().enumerate() {
        session(&d, |s| step(s));
        let now = on_disk(&d, A);
        // The same steps in one memory store give the same caches.
        let mem = WebStorage::default();
        for done in &steps[..=i] {
            done(&mem);
        }
        assert_eq!(now, dump(&mem, A));
        want = now;
    }
    let urls: Vec<_> = want[0].1.iter().map(|e| e.url.clone()).collect();
    assert_eq!(want.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["c1", "c3"]);
    assert_eq!(urls, ["https://a.test/1"]);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn two_sessions_of_one_profile_share_the_caches() {
    let d = dir("two");
    let p = Profile::open(&d).unwrap();
    let (s1, s2) = (p.storage().unwrap(), p.storage().unwrap());
    let saver = Saver::new(p.clone(), s1.clone());
    put(&s1, A, "v", entry("https://a.test/1", b"from one"));
    assert_eq!(dump(&s2, A), dump(&s1, A));
    put(&s2, A, "v", entry("https://a.test/2", b"from two"));
    assert_eq!(dump(&s1, A)[0].1.len(), 2);
    let want = dump(&s1, A);
    drop((saver, s1, s2, p));
    assert_eq!(on_disk(&d, A), want);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_match_after_a_reopen_gives_the_stored_response() {
    let d = dir("match");
    session(&d, |s| {
        let mut e = entry("https://a.test/v", b"english");
        e.vary = vec![("accept-language".into(), "en".into())];
        e.headers.push(("vary".into(), "Accept-Language".into()));
        put(s, A, "v", e);
        put(s, A, "v", entry("https://a.test/p?q=1", b"plain"));
    });
    session(&d, |s| {
        let (en, fr) = (vec![("accept-language".to_string(), "en".to_string())], vec![("accept-language".to_string(), "fr".to_string())]);
        let q = |url, headers| crate::cache_store::Query { url, method: "GET", headers, ignore_search: false, ignore_method: false, ignore_vary: false };
        let got = s.caches().find(A, None, Some(&q("https://a.test/v", &en)), true);
        assert_eq!(&*got[0].body, b"english");
        assert!(s.caches().find(A, None, Some(&q("https://a.test/v", &fr)), true).is_empty());
        assert!(s.caches().find(A, None, Some(&q("https://a.test/p", &[])), true).is_empty());
        let mut ignoring = q("https://a.test/p", &[]);
        ignoring.ignore_search = true;
        let got = s.caches().find(A, Some("v"), Some(&ignoring), true);
        assert_eq!(&*got[0].body, b"plain");
        assert!(s.caches().find(B, None, Some(&q("https://a.test/v", &en)), true).is_empty());
    });
    let _ = std::fs::remove_dir_all(d);
}

/// Two flushes make two frames. Gives the state and the length of the log after each.
fn two_frames(d: &Path) -> ([Vec<(String, Vec<CacheEntry>)>; 2], [u64; 2]) {
    let p = Profile::open(d).unwrap();
    let s = p.storage().unwrap();
    let mut saver = Saver::new(p, s.clone());
    put(&s, A, "v", entry("https://a.test/a", b"aaaa"));
    put(&s, A, "v", entry("https://a.test/b", &binary()));
    saver.flush();
    let (s1, l1) = (dump(&s, A), std::fs::metadata(log_of(d, A)).unwrap().len());
    put(&s, A, "v", entry("https://a.test/c", &binary()));
    assert!(s.caches().delete_entries(A, "v", &crate::cache_store::Query { url: "https://a.test/a", method: "GET", headers: &[], ignore_search: false, ignore_method: false, ignore_vary: false }));
    s.caches().open(A, "w");
    saver.flush();
    let (s2, l2) = (dump(&s, A), std::fs::metadata(log_of(d, A)).unwrap().len());
    assert_ne!(s1, s2);
    drop((saver, s));
    ([s1, s2], [l1, l2])
}

#[test]
fn a_log_cut_at_any_byte_of_the_last_record_opens_with_the_state_before_it() {
    let d = dir("cut");
    let ([s1, s2], [l1, l2]) = two_frames(&d);
    let file = log_of(&d, A);
    let whole = std::fs::read(&file).unwrap();
    assert_eq!(whole.len() as u64, l2);
    let (copy, name) = (dir("cut-copy"), PathBuf::from("caches").join(file.file_name().unwrap()));
    for cut in l1..=l2 {
        copy_dir(&d, &copy);
        std::fs::write(copy.join(&name), &whole[..cut as usize]).unwrap();
        let want = if cut == l2 { &s2 } else { &s1 };
        assert_eq!(&on_disk(&copy, A), want, "cut at {cut} of {l2}");
        // A reader changes nothing: a session that did not write leaves the bytes as they are.
        assert_eq!(std::fs::read(copy.join(&name)).unwrap().len() as u64, cut, "cut at {cut}");
    }
    // The first record cut anywhere gives an empty origin, and the next write makes a good file.
    for cut in 0..l1 {
        copy_dir(&d, &copy);
        std::fs::write(copy.join(&name), &whole[..cut as usize]).unwrap();
        assert!(on_disk(&copy, A).is_empty(), "first record cut at {cut}");
        session(&copy, |s| put(s, A, "n", entry("https://a.test/n", b"new")));
        assert_eq!(on_disk(&copy, A)[0].0, "n", "write after a cut at {cut}");
    }
    let _ = (std::fs::remove_dir_all(d), std::fs::remove_dir_all(copy));
}

#[test]
fn a_write_after_a_cut_log_starts_at_the_last_good_record() {
    let d = dir("cut-write");
    let ([s1, _], [l1, l2]) = two_frames(&d);
    let file = log_of(&d, A);
    let whole = std::fs::read(&file).unwrap();
    std::fs::write(&file, &whole[..(l1 + (l2 - l1) / 2) as usize]).unwrap();
    session(&d, |s| put(s, A, "v", entry("https://a.test/late", b"late")));
    let got = on_disk(&d, A);
    let mut want = s1[0].1.clone();
    want.push(entry("https://a.test/late", b"late"));
    assert_eq!(got, vec![("v".to_string(), want)]);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_damaged_log_is_refused_for_its_origin_only_and_stays_as_it_is() {
    let d = dir("flip");
    let (_, [l1, _]) = two_frames(&d);
    session(&d, |s| put(s, B, "other", entry("https://b.test/o", b"fine")));
    let file = log_of(&d, A);
    let mut bad = std::fs::read(&file).unwrap();
    // A byte in the meta data of the first record (head 26 bytes, frame header 16), which is not the last one.
    assert!(l1 > 60);
    bad[50] ^= 1;
    std::fs::write(&file, &bad).unwrap();
    session(&d, |s| {
        assert!(dump(s, A).is_empty(), "the damaged origin gives no caches");
        put(s, A, "n", entry("https://a.test/n", b"kept in memory"));
        assert_eq!(dump(s, B)[0].1[0].body.as_ref(), b"fine", "other origins are not lost");
        assert_eq!(dump(s, A)[0].0, "n");
    });
    assert_eq!(std::fs::read(&file).unwrap(), bad, "the damaged file is not changed");
    assert_eq!(on_disk(&d, B).len(), 1);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_flipped_byte_in_the_body_of_the_last_record_drops_that_record() {
    let d = dir("flip-last");
    let ([s1, _], _) = two_frames(&d);
    let file = log_of(&d, A);
    let mut b = std::fs::read(&file).unwrap();
    *b.last_mut().unwrap() ^= 1;
    std::fs::write(&file, b).unwrap();
    assert_eq!(on_disk(&d, A), s1);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_flipped_byte_in_an_old_body_is_a_miss_for_that_entry_only() {
    let d = dir("flip-body");
    session(&d, |s| put(s, A, "v", entry("https://a.test/a", b"aaaa")));
    session(&d, |s| put(s, A, "v", entry("https://a.test/b", b"bbbb")));
    let file = log_of(&d, A);
    let mut b = std::fs::read(&file).unwrap();
    let at = b.windows(4).position(|w| w == b"aaaa").unwrap();
    b[at] ^= 1;
    std::fs::write(&file, b).unwrap();
    let got = on_disk(&d, A);
    assert_eq!(got[0].1.len(), 1);
    assert_eq!(&*got[0].1[0].body, b"bbbb");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn an_unrelated_origin_never_reads_the_file_of_another() {
    let d = dir("lazy");
    session(&d, |s| put(s, A, "v", entry("https://a.test/a", &binary())));
    let file = log_of(&d, A);
    std::fs::write(&file, b"not a cache log at all").unwrap();
    session(&d, |s| {
        put(s, B, "v", entry("https://b.test/b", b"b"));
        assert_eq!(dump(s, B).len(), 1);
    });
    assert_eq!(std::fs::read(&file).unwrap(), b"not a cache log at all");
    let _ = std::fs::remove_dir_all(d);
}

/// The bytes that the old code wrote: magic, count, caches, CRC-32. Built here, not by the product code.
fn old_file(list: &[(&str, &str, Vec<CacheEntry>)]) -> Vec<u8> {
    fn s(out: &mut Vec<u8>, v: &str) {
        out.extend((v.len() as u32).to_le_bytes());
        out.extend(v.as_bytes());
    }
    fn pairs(out: &mut Vec<u8>, l: &[(String, String)]) {
        out.extend((l.len() as u32).to_le_bytes());
        for (k, v) in l {
            s(out, k);
            s(out, v);
        }
    }
    let mut out = b"barecs01".to_vec();
    out.extend((list.len() as u32).to_le_bytes());
    for (o, n, es) in list {
        s(&mut out, o);
        s(&mut out, n);
        out.extend((es.len() as u32).to_le_bytes());
        for e in es {
            s(&mut out, &e.url);
            pairs(&mut out, &e.vary);
            out.extend(e.status.to_le_bytes());
            s(&mut out, &e.status_text);
            pairs(&mut out, &e.headers);
            out.extend((e.body.len() as u32).to_le_bytes());
            out.extend(&*e.body);
            s(&mut out, &e.resp_url);
        }
    }
    out.extend(crc32fast::hash(&out).to_le_bytes());
    out
}

fn old_list() -> Vec<(&'static str, &'static str, Vec<CacheEntry>)> {
    vec![
        (A, "v1", vec![entry("https://a.test/1", b"one"), entry("https://a.test/2", &binary())]),
        (A, "v2", vec![]),
        (B, "b", vec![entry("https://b.test/1", b"")]),
    ]
}

fn want_old(o: &str) -> Vec<(String, Vec<CacheEntry>)> {
    old_list().into_iter().filter(|c| c.0 == o).map(|c| (c.1.to_string(), c.2)).collect()
}

#[test]
fn an_old_caches_file_is_taken_over_once() {
    let d = dir("upgrade");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("caches.bin"), old_file(&old_list())).unwrap();
    // A session that does not use the Cache API does not read the old file.
    session(&d, |s| s.set_item(false, A, "k", "v").unwrap());
    assert!(d.join("caches.bin").exists());
    assert_eq!(on_disk(&d, A), want_old(A));
    assert!(!d.join("caches.bin").exists(), "the old file goes after the new data is on disk");
    assert_eq!(on_disk(&d, B), want_old(B));
    assert_eq!(Profile::open(&d).unwrap().load().unwrap().caches.len(), 3);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(d.join("caches")).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::metadata(log_of(&d, A)).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_crash_during_the_upgrade_is_repeated_without_loss() {
    let d = dir("upgrade-crash");
    std::fs::create_dir_all(&d).unwrap();
    let old = old_file(&old_list());
    std::fs::write(d.join("caches.bin"), &old).unwrap();
    assert_eq!(on_disk(&d, A), want_old(A));
    // Crash after the new files, before the old one went: the old file is there again, and a temporary file is left over.
    std::fs::write(d.join("caches.bin"), &old).unwrap();
    std::fs::write(log_of(&d, B).with_extension("tmp"), b"half").unwrap();
    assert_eq!(on_disk(&d, A), want_old(A));
    assert_eq!(on_disk(&d, B), want_old(B));
    assert!(!d.join("caches.bin").exists());
    // Crash with only one of the two files made: the other one is made at the next start.
    std::fs::write(d.join("caches.bin"), &old).unwrap();
    std::fs::remove_file(log_of(&d, B)).unwrap();
    assert_eq!(on_disk(&d, B), want_old(B));
    assert_eq!(on_disk(&d, A), want_old(A));
    // Data that the new code wrote is not replaced by the old file.
    session(&d, |s| put(s, A, "mine", entry("https://a.test/m", b"new")));
    std::fs::write(d.join("caches.bin"), &old).unwrap();
    assert_eq!(on_disk(&d, A).last().unwrap().0, "mine");
    assert!(!d.join("caches.bin").exists());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_damaged_old_file_is_not_lost_and_names_the_file() {
    let d = dir("upgrade-bad");
    std::fs::create_dir_all(&d).unwrap();
    let mut old = old_file(&old_list());
    old[20] ^= 1;
    std::fs::write(d.join("caches.bin"), &old).unwrap();
    assert!(Profile::open(&d).unwrap().load().unwrap_err().contains("caches.bin"));
    session(&d, |s| {
        assert!(dump(s, A).is_empty());
        put(s, B, "x", entry("https://b.test/x", b"x"));
    });
    assert_eq!(std::fs::read(d.join("caches.bin")).unwrap(), old);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn space_of_replaced_entries_comes_back_and_a_reader_keeps_its_entry() {
    let d = dir("compact");
    let body = |n: u8| vec![n; 300 << 10];
    let p = Profile::open(&d).unwrap();
    let s = p.storage().unwrap();
    let mut saver = Saver::new(p, s.clone());
    put(&s, A, "v", entry("https://a.test/keep", &body(1)));
    put(&s, A, "v", entry("https://a.test/big", &body(2)));
    saver.flush();
    let held = s.caches().find(A, None, None, true).remove(0);
    for n in 3..=22u8 {
        put(&s, A, "v", entry("https://a.test/big", &body(n)));
        saver.flush();
    }
    let len = std::fs::metadata(log_of(&d, A)).unwrap().len();
    assert!(len < 2 * (600 << 10) + (1 << 20) + (300 << 10), "6 MiB were written, the file has {len}");
    assert_eq!(&*held.body, &body(1)[..]);
    let got = dump(&s, A);
    assert_eq!(got[0].1.len(), 2);
    assert_eq!(&*got[0].1[0].body, &body(1)[..]);
    assert_eq!(&*got[0].1[1].body, &body(22)[..]);
    drop((saver, s));
    assert_eq!(on_disk(&d, A), got);
    assert!(!log_of(&d, A).with_extension("tmp").exists());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_large_origin_compacts_at_the_end_of_the_session_not_in_a_tick() {
    let d = dir("compact-big");
    let body = |n: u8| vec![n; 1 << 20];
    let p = Profile::open(&d).unwrap();
    let s = p.storage().unwrap();
    let mut saver = Saver::new(p, s.clone());
    for i in 0..5u8 {
        put(&s, A, "v", entry(&format!("https://a.test/{i}"), &body(i)));
    }
    saver.flush();
    for n in 0..12u8 {
        put(&s, A, "v", entry("https://a.test/0", &body(10 + n)));
        saver.flush();
    }
    let file = log_of(&d, A);
    let live = 5 << 20;
    assert!(std::fs::metadata(&file).unwrap().len() > 2 * live, "a copy of 5 MiB waits for the end of the session");
    let want = dump(&s, A);
    drop((saver, s));
    assert!(std::fs::metadata(&file).unwrap().len() < 2 * live + (1 << 20), "the end of the session compacts");
    assert_eq!(on_disk(&d, A), want);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn one_put_on_a_large_store_writes_in_proportion_to_the_entry() {
    let d = dir("bytes");
    session(&d, |s| {
        for i in 0..40 {
            put(s, A, "v", entry(&format!("https://a.test/{i}"), &vec![i as u8; 64 << 10]));
        }
    });
    let before = size(&d);
    assert!(before > 2 << 20);
    // The files that the put changes (the old `caches.bin` and the logs): each file is compared by its bytes. An append counts its new bytes.
    let snap = |d: &Path| -> Vec<(PathBuf, Vec<u8>)> {
        let both = std::fs::read_dir(d).into_iter().flatten().chain(std::fs::read_dir(d.join("caches")).into_iter().flatten()).flatten();
        let mut v: Vec<_> = both.filter(|e| e.path().is_file() && e.file_name() != "profile.lock").map(|e| (e.path(), std::fs::read(e.path()).unwrap())).collect();
        v.sort();
        v
    };
    let old = snap(&d);
    session(&d, |s| put(s, B, "x", entry("https://b.test/x", b"five!")));
    let new = snap(&d);
    let changed: u64 = new.iter().map(|(p, b)| match old.iter().find(|o| &o.0 == p) {
        Some((_, o)) if b.starts_with(o) => (b.len() - o.len()) as u64,
        _ => b.len() as u64,
    }).sum();
    assert!(changed < 1024, "one put of 5 bytes wrote {changed} bytes of the profile files");
    let _ = std::fs::remove_dir_all(d);
}

/// A power cut can leave the length of the file but not the bytes: zeros where the last frame was to go.
#[test]
fn zeros_after_the_last_record_are_dropped_and_the_next_write_works() {
    let d = dir("zeros");
    let want = session(&d, |s| {
        put(s, A, "v", entry("https://a.test/1", b"one"));
        dump(s, A)
    });
    let log = log_of(&d, A);
    let good = std::fs::read(&log).unwrap();
    for n in [1, 15, 16, 17, 4096] {
        std::fs::write(&log, [&good[..], &vec![0; n]].concat()).unwrap();
        assert_eq!(on_disk(&d, A), want, "{n} zeros");
        session(&d, |s| put(s, A, "v", entry("https://a.test/2", b"two")));
        assert_eq!(on_disk(&d, A)[0].1.len(), 2, "{n} zeros, then a write");
    }
    let _ = std::fs::remove_dir_all(d);
}
