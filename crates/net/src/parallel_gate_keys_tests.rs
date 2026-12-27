//! The `Gate` keeps a count for each key: a full key does not hold another key, a slot that is given back wakes a waiter of its own key,
//! and the map is empty at rest.

use crate::http::Server;
use crate::parallel::{Gate, MAX_CONNECTING};
use bare_url::Scheme;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

fn key(name: &str) -> Server {
    (Scheme::Https, name.to_string(), 443)
}

const LIMIT: Duration = Duration::from_secs(10);

#[test]
fn the_gate_lets_at_most_max_connecting_in_at_once_for_one_key() {
    let gate = Arc::new(Gate::default());
    let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let (gate, now, most) = (gate.clone(), now.clone(), most.clone());
            std::thread::spawn(move || {
                let _inside = gate.enter(&key("a"), false);
                most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(20));
                now.fetch_sub(1, Ordering::SeqCst);
            })
        })
        .collect();
    threads.into_iter().for_each(|t| t.join().unwrap());
    assert_eq!(most.load(Ordering::SeqCst), MAX_CONNECTING);
    assert_eq!(gate.keys(), 0, "the map is not empty at rest");
}

#[test]
fn a_full_key_does_not_hold_another_key() {
    let gate = Gate::default();
    let held: Vec<_> = (0..MAX_CONNECTING).map(|_| gate.enter(&key("dead"), false)).collect();
    // These return at once. If they waited, the test would not end.
    let others: Vec<_> = (0..MAX_CONNECTING).map(|_| gate.enter(&key("live"), false)).collect();
    assert_eq!(gate.keys(), 2);
    drop((held, others));
    assert_eq!(gate.keys(), 0);
}

#[test]
fn a_freed_slot_wakes_a_waiter_of_its_own_key_whoever_else_waits() {
    let gate = Arc::new(Gate::default());
    let (a, b): (Vec<_>, Vec<_>) = ((0..MAX_CONNECTING).map(|_| gate.enter(&key("a"), false)).collect(), (0..MAX_CONNECTING).map(|_| gate.enter(&key("b"), false)).collect());
    let (tx, rx) = mpsc::channel();
    // Waiters of b come first, so they sit ahead of the waiters of a on any shared queue. Each holds its slot until the test ends.
    let (done, wait) = mpsc::channel::<()>();
    let wait = Arc::new(std::sync::Mutex::new(wait));
    let waiters: Vec<_> = ["b", "b", "a"]
        .into_iter()
        .map(|name| {
            let (gate, tx, wait) = (gate.clone(), tx.clone(), wait.clone());
            let t = std::thread::spawn(move || {
                let _inside = gate.enter(&key(name), false);
                tx.send(name).unwrap();
                wait.lock().unwrap().recv().ok();
            });
            // The waiter must be in the queue before the next one starts: it cannot enter, so give it time to block.
            std::thread::sleep(Duration::from_millis(30));
            t
        })
        .collect();
    assert!(rx.try_recv().is_err(), "a waiter went in while its key was full");
    drop(a);
    assert_eq!(rx.recv_timeout(LIMIT).expect("the waiter of a was not woken"), "a");
    drop(b);
    for _ in 0..2 {
        assert_eq!(rx.recv_timeout(LIMIT).expect("a waiter of b was not woken"), "b");
    }
    drop(done);
    waiters.into_iter().for_each(|t| t.join().unwrap());
    assert_eq!(gate.keys(), 0);
}

#[test]
fn a_slot_comes_back_after_a_panic() {
    let gate = Arc::new(Gate::default());
    for _ in 0..4 {
        let g = gate.clone();
        assert!(std::thread::spawn(move || {
            let _inside = g.enter(&key("a"), false);
            panic!("a handshake fails");
        })
        .join()
        .is_err());
    }
    let _again: Vec<_> = (0..MAX_CONNECTING).map(|_| gate.enter(&key("a"), false)).collect();
    assert_eq!(gate.keys(), 1);
}

#[test]
fn the_first_set_up_of_a_lone_key_runs_alone_and_then_two_run_together() {
    let gate = Arc::new(Gate::default());
    let first = gate.enter(&key("new"), true);
    let (tx, rx) = mpsc::channel();
    let (done, wait) = mpsc::channel::<()>();
    let wait = Arc::new(std::sync::Mutex::new(wait));
    let waiters: Vec<_> = (0..MAX_CONNECTING + 1)
        .map(|i| {
            let (gate, tx, wait) = (gate.clone(), tx.clone(), wait.clone());
            let t = std::thread::spawn(move || {
                let _inside = gate.enter(&key("new"), true);
                tx.send(i).unwrap();
                wait.lock().unwrap().recv().ok();
            });
            std::thread::sleep(Duration::from_millis(30));
            t
        })
        .collect();
    assert!(rx.try_recv().is_err(), "a second set-up started beside the first one");
    drop(first);
    // All the slots are free now: two waiters go in at once, the third waits for one of them.
    for _ in 0..MAX_CONNECTING {
        rx.recv_timeout(LIMIT).expect("a waiter was not woken when the first set-up ended");
    }
    assert!(rx.try_recv().is_err(), "more than the limit went in");
    drop(done);
    rx.recv_timeout(LIMIT).expect("the last waiter was not woken");
    waiters.into_iter().for_each(|t| t.join().unwrap());
    assert_eq!(gate.keys(), 0);
}

#[test]
fn a_lone_key_is_free_again_after_a_failed_first_set_up() {
    let gate = Arc::new(Gate::default());
    let g = gate.clone();
    assert!(std::thread::spawn(move || {
        let _inside = g.enter(&key("new"), true);
        panic!("a handshake fails");
    })
    .join()
    .is_err());
    assert_eq!(gate.keys(), 0);
    let _two: Vec<_> = (0..MAX_CONNECTING).map(|_| gate.enter(&key("new"), false)).collect();
}

/// A small generator with a fixed seed: the same run each time.
fn next(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

/// Many threads take and give slots of a few keys, some lone, some with a panic while they hold a slot. No key has more than the limit
/// inside, every thread ends (a lost wake-up leaves a waiter for ever), and the map is empty at the end.
#[test]
fn a_randomized_run_of_many_threads_and_keys_ends_with_an_empty_map() {
    const KEYS: usize = 5;
    for seed in 1..=6u64 {
        let gate = Arc::new(Gate::default());
        let inside: Arc<Vec<AtomicUsize>> = Arc::new((0..KEYS).map(|_| AtomicUsize::new(0)).collect());
        let too_many = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let threads = 24;
        for t in 0..threads {
            let (gate, inside, tx, too_many) = (gate.clone(), inside.clone(), tx.clone(), too_many.clone());
            std::thread::spawn(move || {
                let mut state = seed * 7919 + t as u64 * 104729 + 1;
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    for _ in 0..80 {
                        let k = (next(&mut state) % KEYS as u64) as usize;
                        let lone = next(&mut state) % 3 == 0;
                        let hold = Duration::from_micros(next(&mut state) % 400);
                        let boom = next(&mut state) % 19 == 0;
                        // A panic while a slot is held: the guard gives it back on unwind.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            let _slot = gate.enter(&key(&format!("k{k}")), lone);
                            let now = inside[k].fetch_add(1, Ordering::SeqCst) + 1;
                            too_many.fetch_or(now > MAX_CONNECTING, Ordering::SeqCst);
                            std::thread::sleep(hold);
                            inside[k].fetch_sub(1, Ordering::SeqCst);
                            if boom {
                                panic!("a handshake fails");
                            }
                        }));
                    }
                }));
                tx.send(result.is_ok()).unwrap();
            });
        }
        for _ in 0..threads {
            assert!(rx.recv_timeout(Duration::from_secs(30)).expect("a waiter was never woken"));
        }
        assert!(!too_many.load(Ordering::SeqCst), "a key had more than the limit inside (seed {seed})");
        assert_eq!(gate.keys(), 0, "seed {seed}");
    }
}
