//! Microbench of `bare_os::cold`: the time of a touch that reads one cold 64 KiB block back from the spill file (the page cache holds
//! the bytes: `evict` wrote them just before). Prints p50, p99 and the maximum in microseconds, and the same for a touch of an armed
//! block (no file read).
//!   cold_restore [ROUNDS]
use bare_os::cold::{self, BLOCK};
use bare_os::pages;
use std::time::Instant;

fn main() {
    let rounds: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(2000);
    assert!(cold::install(), "no fault handler on this target");
    let p = pages::map(BLOCK).unwrap();
    // SAFETY: `map` gave BLOCK read-write bytes.
    unsafe { std::slice::from_raw_parts_mut(p.as_ptr(), BLOCK) }.iter_mut().enumerate().for_each(|(i, b)| *b = i as u8);
    let mask = ((1u32 << (BLOCK / pages::PAGE)) - 2) as u16;
    let (mut restore, mut unarm) = (Vec::with_capacity(rounds), Vec::with_capacity(rounds));
    for i in 0..rounds {
        // SAFETY: the block is ours; no system call gets a pointer into it.
        unsafe {
            cold::arm(p, mask).unwrap();
            let t = Instant::now();
            std::hint::black_box(p.as_ptr().add(BLOCK - 1).read_volatile());
            unarm.push(t.elapsed().as_nanos() as u64);
            cold::forget(p);
            cold::arm(p, mask).unwrap();
            cold::evict(p).unwrap();
            let t = Instant::now();
            let b = p.as_ptr().add(BLOCK / 2 + i % 1000).read_volatile();
            restore.push(t.elapsed().as_nanos() as u64);
            assert_eq!(b, (BLOCK / 2 + i % 1000) as u8);
            cold::forget(p);
        }
    }
    for (name, mut v) in [("restore", restore), ("unarm", unarm)] {
        v.sort_unstable();
        let at = |q: f64| v[((v.len() - 1) as f64 * q) as usize] as f64 / 1000.0;
        println!("{name}: rounds={rounds} p50_us={:.1} p99_us={:.1} max_us={:.1}", at(0.5), at(0.99), at(1.0));
    }
}
