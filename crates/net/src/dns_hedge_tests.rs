//! `lookup` against fake DNS servers on loopback: silent, slow, wrong, and half-working servers.
//! Each fake answers on its own UDP port, so the tests need no port 53 and no root.

use super::tests::{record, reply};
use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

/// What a fake server does with one kind of question.
#[derive(Clone, Copy)]
enum Act {
    Answer,
    Delay(u64), // answer after this many ms
    Drop,       // say nothing
    Nx,         // "no such name"
    Servfail,
    WrongId,
    WrongQuestion,
    Truncate, // "truncated": the client must ask again over TCP
    Alias,    // every name but "target.test" is an alias of "target.test", without an address
}

struct Fake {
    addr: SocketAddr,
    seen: Arc<AtomicUsize>, // UDP questions received
    stop: Arc<AtomicBool>,
    n: u8,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

impl Fake {
    fn v4(&self) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, self.n))
    }
    fn v6(&self) -> IpAddr {
        IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, self.n.into()))
    }
}

fn qtype_of(q: &[u8]) -> u16 {
    let (_, pos) = read_name(q, 12).unwrap();
    u16::from_be_bytes([q[pos], q[pos + 1]])
}

/// The good answer of fake number `n`: A gives 10.0.0.n (TTL 300), AAAA gives 2001:db8::n (TTL 120).
fn good(q: &[u8], n: u8) -> Vec<u8> {
    if qtype_of(q) == TYPE_A {
        reply(q, 0, &record(&[0xC0, 12], TYPE_A, 300, &[10, 0, 0, n]), 1)
    } else {
        let ip = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, n.into());
        reply(q, 0, &record(&[0xC0, 12], TYPE_AAAA, 120, &ip.octets()), 1)
    }
}

/// The reply of an `act`, and how long to wait before sending it. `None`: no reply.
fn react(act: Act, q: &[u8], n: u8) -> Option<(u64, Vec<u8>)> {
    Some(match act {
        Act::Drop => return None,
        Act::Answer => (0, good(q, n)),
        Act::Delay(ms) => (ms, good(q, n)),
        Act::Nx => {
            let mut r = reply(q, 0, &[], 0);
            r[3] |= 3;
            (0, r)
        }
        Act::Servfail => {
            let mut r = reply(q, 0, &[], 0);
            r[3] |= 2;
            (0, r)
        }
        Act::WrongId => {
            let mut r = good(q, n);
            r[1] ^= 1;
            (0, r)
        }
        Act::WrongQuestion => {
            let mut other = q.to_vec();
            other[13] ^= 1; // another first letter in the question name
            (0, good(&other, n))
        }
        Act::Truncate => (0, reply(q, 0x02, &[], 0)),
        Act::Alias => {
            if read_name(q, 12).unwrap().0 == "target.test" {
                (0, good(q, n))
            } else {
                (0, reply(q, 0, &record(&[0xC0, 12], TYPE_CNAME, 300, b"\x06target\x04test\x00"), 1))
            }
        }
    })
}

/// A fake server: `a` is what it does with A questions, `aaaa` what it does with AAAA questions.
/// With `Act::Truncate` it also answers over TCP (a good answer) on the same port.
fn fake(a: Act, aaaa: Act, n: u8) -> Fake {
    let (udp, tcp, addr) = (0..100)
        .find_map(|_| {
            let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
            let addr = udp.local_addr().unwrap();
            std::net::TcpListener::bind(addr).ok().map(|tcp| (udp, tcp, addr))
        })
        .expect("a port that is free for UDP and TCP");
    udp.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let (seen, stop) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
    let (seen2, stop2) = (seen.clone(), stop.clone());
    std::thread::spawn(move || {
        let mut buf = [0u8; 512];
        while !stop2.load(Relaxed) {
            let Ok((len, from)) = udp.recv_from(&mut buf) else { continue };
            seen2.fetch_add(1, Relaxed);
            let q = buf[..len].to_vec();
            let act = if qtype_of(&q) == TYPE_A { a } else { aaaa };
            match react(act, &q, n) {
                Some((0, r)) => drop(udp.send_to(&r, from)),
                Some((ms, r)) => {
                    let udp = udp.try_clone().unwrap();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(ms));
                        let _ = udp.send_to(&r, from);
                    });
                }
                None => {}
            }
        }
    });
    let stop3 = stop.clone();
    tcp.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        while !stop3.load(Relaxed) {
            let Ok((mut s, _)) = tcp.accept() else {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            };
            s.set_nonblocking(false).unwrap();
            let mut len = [0u8; 2];
            if s.read_exact(&mut len).is_err() {
                continue;
            }
            let mut q = vec![0; u16::from_be_bytes(len).into()];
            if s.read_exact(&mut q).is_err() {
                continue;
            }
            let r = good(&q, n);
            let _ = s.write_all(&(r.len() as u16).to_be_bytes());
            let _ = s.write_all(&r);
        }
    });
    Fake { addr, seen, stop, n }
}

fn both(act: Act, n: u8) -> Fake {
    fake(act, act, n)
}

/// `lookup` over the fakes, and how long it took.
fn look(servers: &[&Fake], name: &str) -> (Result<(Vec<IpAddr>, u32), String>, Duration) {
    let addrs: Vec<SocketAddr> = servers.iter().map(|f| f.addr).collect();
    let t = Instant::now();
    let r = lookup(health(), &addrs, name);
    (r, t.elapsed())
}

/// A memory of silent servers for one test. The tests run at the same time, so they do not share the real one.
fn health() -> &'static Mutex<Silent> {
    Box::leak(Box::new(Mutex::new(Silent::new())))
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn both_answers_in_time_give_the_a_list_then_the_aaaa_list() {
    let s = both(Act::Answer, 1);
    let (r, took) = look(&[&s], "a.test");
    assert_eq!(r, Ok((vec![s.v4(), s.v6()], 120))); // the smallest TTL of both answers
    assert!(took < ms(500));
    assert_eq!(s.seen.load(Relaxed), 2); // one A and one AAAA question, no more
}

#[test]
fn two_good_servers_get_no_extra_packets() {
    let (s1, s2) = (both(Act::Answer, 1), both(Act::Answer, 2));
    let (r, _) = look(&[&s1, &s2], "a.test");
    assert_eq!(r.unwrap().0, vec![s1.v4(), s1.v6()]);
    assert_eq!((s1.seen.load(Relaxed), s2.seen.load(Relaxed)), (2, 0));
}

#[test]
fn a_silent_first_server_costs_about_the_hedge_time() {
    let (silent, good) = (both(Act::Drop, 1), both(Act::Answer, 2));
    let (r, took) = look(&[&silent, &good], "a.test");
    assert_eq!(r.unwrap().0, vec![good.v4(), good.v6()]);
    assert!(took < ms(2500), "took {took:?}");
}

#[test]
fn a_slow_server_alone_still_answers() {
    let slow = both(Act::Delay(2500), 1);
    let (r, took) = look(&[&slow], "a.test");
    assert_eq!(r.unwrap().0, vec![slow.v4(), slow.v6()]);
    assert!(took >= ms(2400));
}

#[test]
fn a_fast_second_server_wins_over_a_slow_first_one() {
    let (slow, fast) = (both(Act::Delay(2500), 1), both(Act::Answer, 2));
    let (r, took) = look(&[&slow, &fast], "a.test");
    assert_eq!(r.unwrap().0, vec![fast.v4(), fast.v6()]);
    assert!(took < ms(2000), "took {took:?}");
}

#[test]
fn a_server_that_drops_aaaa_still_gives_its_ipv4_address() {
    let s = fake(Act::Answer, Act::Drop, 1);
    let (r, took) = look(&[&s], "a.test");
    assert_eq!(r.unwrap().0, vec![s.v4()]);
    assert!(took < ms(1000), "took {took:?}");
}

#[test]
fn a_server_that_drops_a_still_gives_its_ipv6_address() {
    let s = fake(Act::Drop, Act::Answer, 1);
    let (r, took) = look(&[&s], "a.test");
    assert_eq!(r.unwrap().0, vec![s.v6()]);
    assert!(took < ms(1000), "took {took:?}");
}

#[test]
fn an_aaaa_error_does_not_hide_the_ipv4_address() {
    let s = fake(Act::Answer, Act::Servfail, 1);
    assert_eq!(look(&[&s], "a.test").0.unwrap().0, vec![s.v4()]);
}

#[test]
fn a_late_a_answer_does_not_hold_back_the_ipv6_address() {
    let s = fake(Act::Delay(600), Act::Answer, 1);
    let (r, took) = look(&[&s], "a.test");
    assert_eq!(r.unwrap().0, vec![s.v6()]);
    assert!(took < ms(500), "took {took:?}");
}

#[test]
fn two_answers_in_the_same_window_both_count() {
    let s = both(Act::Delay(200), 1);
    let (r, _) = look(&[&s], "a.test");
    assert_eq!(r.unwrap().0, vec![s.v4(), s.v6()]);
}

#[test]
fn an_answer_with_only_one_family_is_cached_for_a_short_time() {
    let s = fake(Act::Answer, Act::Drop, 1);
    let (r, _) = look(&[&s], "a.test");
    assert_eq!(r.unwrap().1, PARTIAL_TTL); // the record says 300 s
    let s = both(Act::Answer, 1);
    assert_eq!(look(&[&s], "a.test").0.unwrap().1, 120); // a full answer keeps its TTL
}

#[test]
fn no_such_host_stays_no_such_host() {
    let (nx, silent) = (both(Act::Nx, 1), both(Act::Drop, 2));
    let (r, took) = look(&[&nx, &silent], "a.test");
    assert_eq!(r, Err("no such host: a.test".to_string()));
    assert!(took < ms(500));
    let (r, took) = look(&[&silent, &nx], "a.test");
    assert_eq!(r, Err("no such host: a.test".to_string()));
    assert!(took < ms(2500), "took {took:?}");
}

#[test]
fn an_alias_without_an_address_is_followed() {
    let s = both(Act::Alias, 1);
    assert_eq!(look(&[&s], "www.test").0.unwrap().0, vec![s.v4(), s.v6()]);
}

#[test]
fn a_server_error_moves_on_to_the_next_server() {
    let (bad, good) = (both(Act::Servfail, 1), both(Act::Answer, 2));
    let (r, took) = look(&[&bad, &good], "a.test");
    assert_eq!(r.unwrap().0, vec![good.v4(), good.v6()]);
    assert!(took < ms(500));
}

#[test]
fn a_server_that_always_errors_gives_an_error() {
    let bad = both(Act::Servfail, 1);
    let (r, took) = look(&[&bad], "a.test");
    assert_eq!(r, Err("DNS server error, code 2".to_string()));
    assert!(took < ms(500));
}

#[test]
fn a_wrong_id_or_a_wrong_question_is_never_accepted() {
    for act in [Act::WrongId, Act::WrongQuestion] {
        let bad = both(act, 1);
        let (r, _) = look(&[&bad], "a.test");
        assert!(r.is_err());
        let good = both(Act::Answer, 2);
        let (r, _) = look(&[&bad, &good], "a.test");
        assert_eq!(r.unwrap().0, vec![good.v4(), good.v6()]);
    }
}

#[test]
fn a_truncated_answer_goes_to_tcp() {
    let s = both(Act::Truncate, 1);
    assert_eq!(look(&[&s], "a.test").0.unwrap().0, vec![s.v4(), s.v6()]);
}

#[test]
fn a_dead_port_gives_an_error_at_once() {
    // Nothing listens: the kernel says "connection refused" to the connected UDP socket.
    let addr = {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.local_addr().unwrap()
    };
    let t = Instant::now();
    assert!(lookup(health(), &[addr], "a.test").is_err());
    assert!(t.elapsed() < ms(1000));
}

#[test]
fn a_silent_server_goes_last_for_a_while_and_then_first_again() {
    let (silent, good) = (both(Act::Drop, 1), both(Act::Answer, 2));
    let (h, servers) = (health(), [silent.addr, good.addr]);
    assert_eq!(lookup(h, &servers, "a.test").unwrap().0, vec![good.v4(), good.v6()]); // pays the hedge time once
    let before = silent.seen.load(Relaxed);
    assert_eq!(before, 2);
    let t = Instant::now();
    assert_eq!(lookup(h, &servers, "b.test").unwrap().0, vec![good.v4(), good.v6()]);
    assert!(t.elapsed() < ms(500), "the second name took {:?}", t.elapsed());
    assert_eq!(silent.seen.load(Relaxed), before); // the silent server got no question
    assert_eq!(h.lock().unwrap().until.len(), 1);
}

#[test]
fn the_memory_orders_expires_and_follows_the_server_list() {
    let (a, b, c): (SocketAddr, SocketAddr, SocketAddr) = ("127.0.0.1:1".parse().unwrap(), "127.0.0.1:2".parse().unwrap(), "127.0.0.1:3".parse().unwrap());
    let (now, mut m) = (Instant::now(), Silent::new());
    assert_eq!(m.order(&[a, b, c], now), [a, b, c]);
    m.mark(&[a, b, c], &[a, b], now);
    assert_eq!(m.order(&[a, b, c], now + ms(1)), [c, a, b]); // silent ones last, in their old order
    assert_eq!(m.order(&[a, b, c], now + SILENT_FOR + ms(1)), [a, b, c]); // the memory ends
    m.mark(&[a, b, c], &[a], now);
    m.clear(a); // a answered
    assert_eq!(m.order(&[a, b, c], now + ms(1)), [a, b, c]);
    m.mark(&[a, b, c], &[a], now);
    assert_eq!(m.order(&[b, a], now + ms(1)), [b, a]); // another list: the memory is gone
    assert!(m.until.is_empty());
    m.mark(&[a, b, c], &[a], now); // a late mark for an old list is dropped
    assert!(m.until.is_empty());
}

/// The threads of this process now. Linux only.
fn threads() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    status.lines().find_map(|l| l.strip_prefix("Threads:")).unwrap().trim().parse().unwrap()
}

/// 30 new names at the same time. Give the most threads that the lookups add to the 30 threads of their callers,
/// seen in `window`. The callers stay alive until their lookup ends, so the fake servers must be slow or silent.
fn burst_extra_threads(servers: &[&Fake], window: Duration) -> usize {
    let addrs: Vec<SocketAddr> = servers.iter().map(|f| f.addr).collect();
    let h = health();
    let base = threads();
    for i in 0..30 {
        let addrs = addrs.clone();
        std::thread::spawn(move || drop(lookup(h, &addrs, &format!("n{i}.test"))));
    }
    let (end, mut peak) = (Instant::now() + window, 0);
    while Instant::now() < end {
        peak = peak.max(threads());
        std::thread::sleep(ms(2));
    }
    peak.saturating_sub(base + 30)
}

#[test]
#[ignore = "counts the threads of the whole process: run it alone, with --test-threads=1 --nocapture"]
fn threads_of_a_burst_of_30_new_names() {
    let silent = both(Act::Drop, 1);
    println!("one silent server, first 1.5 s: {} extra threads", burst_extra_threads(&[&silent], ms(1500)));
    let (silent, good) = (both(Act::Drop, 1), both(Act::Answer, 2));
    println!("silent + good server, first 3 s: {} extra threads", burst_extra_threads(&[&silent, &good], ms(3000)));
}
