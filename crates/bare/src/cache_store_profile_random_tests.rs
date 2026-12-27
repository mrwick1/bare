//! A seeded random run of the Cache API of a profile against a plain model: puts (small and large), deletes of entries and of caches,
//! flushes (some of them compact) and reopens. After each reopen, and at the end, the profile must hold what the model holds.

use crate::browser_navigation_storage::WebStorage;
use crate::cache_store::{CacheEntry, Query};
use std::path::PathBuf;

const ORIGINS: [&str; 2] = ["https://a.test", "https://b.test"];
const CACHES: [&str; 3] = ["c0", "c1", "c2"];

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// The caches of one origin: names in order, each with (url, body) in order. A put of a known URL moves the entry to the end.
type Model = Vec<(String, Vec<(String, Vec<u8>)>)>;

fn dump(s: &WebStorage, o: &str) -> Model {
    let names = s.caches().names(o);
    names.into_iter().map(|n| { let e = s.caches().find(o, Some(&n), None, false); (n, e.into_iter().map(|e| (e.url, e.body.to_vec())).collect()) }).collect()
}

fn body(r: &mut Rng) -> Vec<u8> {
    // Mostly small, sometimes empty, rarely large: large ones make the log pass its floor and compact.
    let n = match r.below(100) {
        0..=9 => 0,
        10..=93 => r.below(2000),
        _ => 300_000 + r.below(400_000),
    };
    let seed = r.next() as u8;
    (0..n).map(|i| (i as u8).wrapping_mul(7).wrapping_add(seed)).collect()
}

fn run(seed: u64, steps: usize) {
    let d: PathBuf = std::env::temp_dir().join(format!("bare-cache-random-{}-{seed}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut model: [Model; 2] = [Vec::new(), Vec::new()];
    let open = || {
        let s = WebStorage::default();
        s.parts().use_caches_disk(&d);
        s
    };
    let mut s = open();
    for step in 0..steps {
        let oi = r.below(2);
        let o = ORIGINS[oi];
        let name = CACHES[r.below(3)];
        let at = |m: &mut Model, name: &str| -> usize { m.iter().position(|c| c.0 == name).unwrap_or_else(|| { m.push((name.into(), Vec::new())); m.len() - 1 }) };
        match r.below(100) {
            0..=54 => {
                let url = format!("{o}/u{}", r.below(5));
                let b = body(&mut r);
                let c = at(&mut model[oi], name);
                model[oi][c].1.retain(|e| e.0 != url);
                model[oi][c].1.push((url.clone(), b.clone()));
                s.caches().open(o, name);
                let e = CacheEntry { url, vary: vec![], status: 200, status_text: "OK".into(), headers: vec![], body: b.into(), resp_url: String::new() };
                assert!(s.caches().put(o, name, &[], e));
            }
            55..=69 => {
                let url = format!("{o}/u{}", r.below(5));
                let q = Query { url: &url, method: "GET", headers: &[], ignore_search: false, ignore_method: false, ignore_vary: false };
                let known = model[oi].iter().position(|c| c.0 == name);
                let had = known.is_some_and(|c| model[oi][c].1.iter().any(|e| e.0 == url));
                if let Some(c) = known {
                    model[oi][c].1.retain(|e| e.0 != url);
                }
                assert_eq!(s.caches().delete_entries(o, name, &q), had, "seed {seed} step {step}");
            }
            70..=74 => {
                let known = model[oi].iter().position(|c| c.0 == name);
                if let Some(c) = known {
                    model[oi].remove(c);
                }
                assert_eq!(s.caches().delete(o, name), known.is_some(), "seed {seed} step {step}");
            }
            75..=79 => {
                at(&mut model[oi], name);
                s.caches().open(o, name);
            }
            80..=91 => s.caches().flush(false).unwrap(),
            _ => {
                // Reopen: with the last flush, or after a flush that is not the last (as a stop would leave it).
                s.caches().flush(r.below(2) == 0).unwrap();
                drop(s);
                s = open();
                for (i, o) in ORIGINS.iter().enumerate() {
                    assert_eq!(dump(&s, o), model[i], "seed {seed} step {step}: after a reopen");
                }
            }
        }
        for (i, o) in ORIGINS.iter().enumerate() {
            assert_eq!(dump(&s, o), model[i], "seed {seed} step {step}: in the session");
        }
    }
    s.caches().flush(true).unwrap();
    drop(s);
    let s = open();
    for (i, o) in ORIGINS.iter().enumerate() {
        assert_eq!(dump(&s, o), model[i], "seed {seed}: at the end");
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn random_puts_deletes_flushes_and_reopens_match_a_plain_model() {
    for seed in 1..=40 {
        run(seed, 120);
    }
}
