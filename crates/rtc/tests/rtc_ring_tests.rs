//! The sample ring: order, a full ring, wrap-around and two threads.

use bare_rtc::ring::Ring;

#[test]
fn push_and_pop_keep_order() {
    let (tx, rx) = Ring::new(16);
    assert_eq!(tx.push(&[1, 2, 3]), 3);
    assert_eq!(tx.push(&[4, 5]), 2);
    assert_eq!(rx.len(), 5);
    assert_eq!(tx.free(), 11);
    let mut out = [0; 8];
    assert_eq!(rx.pop(&mut out), 5);
    assert_eq!(out[..5], [1, 2, 3, 4, 5]);
    assert!(rx.is_empty());
}

#[test]
fn push_past_capacity_is_short() {
    let (tx, rx) = Ring::new(4);
    assert_eq!(tx.push(&[1, 2, 3, 4, 5, 6]), 4);
    assert_eq!(tx.free(), 0);
    assert_eq!(tx.push(&[7]), 0);
    let mut out = [0; 6];
    assert_eq!(rx.pop(&mut out), 4);
    assert_eq!(out[..4], [1, 2, 3, 4]);
}

#[test]
fn wrap_around_keeps_order() {
    let (tx, rx) = Ring::new(8);
    let (mut next, mut want) = (0i16, 0i16);
    for _ in 0..100 {
        let block: [i16; 5] = std::array::from_fn(|i| next + i as i16);
        assert_eq!(tx.push(&block), 5);
        next += 5;
        let mut out = [0; 5];
        assert_eq!(rx.pop(&mut out), 5);
        for s in out {
            assert_eq!(s, want);
            want += 1;
        }
    }
}

#[test]
fn two_threads_move_a_million_samples() {
    const N: usize = 1_000_000;
    let (tx, rx) = Ring::new(1024);
    let producer = std::thread::spawn(move || {
        let (mut sent, mut block) = (0, [0i16; 333]);
        while sent < N {
            let n = block.len().min(N - sent);
            for (i, s) in block[..n].iter_mut().enumerate() {
                *s = (sent + i) as i16;
            }
            let pushed = tx.push(&block[..n]);
            if pushed == 0 {
                std::thread::yield_now();
            }
            sent += pushed;
        }
    });
    let (mut got, mut out) = (0, [0i16; 500]);
    while got < N {
        let n = rx.pop(&mut out);
        if n == 0 {
            std::thread::yield_now();
        }
        for &s in &out[..n] {
            assert_eq!(s, got as i16, "sample {got}");
            got += 1;
        }
    }
    producer.join().unwrap();
    assert!(rx.is_empty());
}
