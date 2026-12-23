//! The baseline for the binary size and the cost of the loop: two threads that send one 120-byte UDP packet every 20 ms to each
//! other for `SECS` seconds, with the same blocking socket and read timeout, and no WebRTC.

use std::net::UdpSocket;
use std::time::{Duration, Instant};

fn main() {
    let secs: u64 = std::env::var("SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(30);
    let (a, b) = (UdpSocket::bind("127.0.0.1:0").unwrap(), UdpSocket::bind("127.0.0.1:0").unwrap());
    let (pa, pb) = (a.local_addr().unwrap(), b.local_addr().unwrap());
    let run = move |s: UdpSocket, to: std::net::SocketAddr| {
        let (end, mut next, mut buf, mut got) = (Instant::now() + Duration::from_secs(secs), Instant::now(), [0u8; 2000], 0u64);
        while Instant::now() < end {
            if Instant::now() >= next {
                s.send_to(&[0x5a; 120], to).unwrap();
                next += Duration::from_millis(20);
            }
            s.set_read_timeout(Some(next.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)))).unwrap();
            if s.recv_from(&mut buf).is_ok() {
                got += 1;
            }
        }
        got
    };
    let t = std::thread::spawn(move || run(a, pb));
    let g = run(b, pa);
    println!("got={} {} peak_kib={}", t.join().unwrap(), g, peak_kib());
}

/// The peak resident memory of the process (`VmHWM`), in KiB.
fn peak_kib() -> String {
    std::fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with("VmHWM")).unwrap_or("").split_whitespace().nth(1).unwrap_or("?").to_string()
}
