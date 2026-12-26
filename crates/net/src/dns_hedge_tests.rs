//! `lookup` against fake DNS servers on loopback: silent, slow, wrong, and half-working servers.
//! Each fake answers on its own UDP port, so the tests need no port 53 and no root.

use super::tests::{record, reply};
use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

/// What a fake server does with one kind of question.
#[derive(Clone, Copy, Debug)]
enum Act {
    Answer,
    Delay(u64), // answer after this many ms
    Drop,       // say nothing
    Nx,         // "no such name"
    SlowNx(u64), // "no such name" after this many ms
    Servfail,
    WrongId,
    WrongQuestion,
    Truncate, // "truncated": the client must ask again over TCP
    Garbage,  // the right ID, then bytes that are no DNS answer
    Forge,    // first a good-looking answer with other addresses from another port and from another address, then the real answer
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

/// The number of the addresses that no good server gives. A wrong or forged answer carries them. They must never come out of `lookup`.
const POISON: u8 = 66;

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
        Act::SlowNx(ms) => {
            let mut r = reply(q, 0, &[], 0);
            r[3] |= 3;
            (ms, r)
        }
        Act::Servfail => {
            let mut r = reply(q, 0, &[], 0);
            r[3] |= 2;
            (0, r)
        }
        Act::WrongId => {
            let mut r = good(q, POISON);
            r[1] ^= 1;
            (0, r)
        }
        Act::WrongQuestion => {
            let mut other = q.to_vec();
            other[13] ^= 1; // another first letter in the question name
            (0, good(&other, POISON))
        }
        Act::Garbage => (0, [&q[..2], &[0x81, 0x80, 0xFF, 0xFF, 0xC0, 0x0C, 0x00][..], &[0xC0; 30][..]].concat()),
        Act::Forge => (150, good(q, n)),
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
    fake_on("127.0.0.1", a, aaaa, n).unwrap()
}

/// The same on the address `host`. `None` if this machine has no such address.
fn fake_on(host: &str, a: Act, aaaa: Act, n: u8) -> Option<Fake> {
    let (udp, tcp, addr) = (0..100).find_map(|_| {
        let udp = UdpSocket::bind((host, 0)).ok()?;
        let addr = udp.local_addr().unwrap();
        std::net::TcpListener::bind(addr).ok().map(|tcp| (udp, tcp, addr))
    })?;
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
            if matches!(act, Act::Forge) {
                // Same ID, same question, other addresses. From the same address but another port, and from another address.
                let forged = good(&q, POISON);
                for src in ["127.0.0.1:0", "127.0.0.2:0", "[::1]:0"] {
                    if let Ok(other) = UdpSocket::bind(src) {
                        let _ = other.send_to(&forged, from);
                    }
                }
            }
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
    Some(Fake { addr, seen, stop, n })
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
    assert_eq!(silent.seen.load(Relaxed), 0); // the first server said it: no question to the second
}

#[test]
fn a_no_such_host_of_a_later_server_waits_for_a_silent_first_server() {
    // The first server may know the name. It gets its `TIMEOUT` before the second server says "no such host". Before: 10 s.
    let (silent, nx) = (both(Act::Drop, 1), both(Act::Nx, 2));
    let (r, took) = look(&[&silent, &nx], "a.test");
    assert_eq!(r, Err("no such host: a.test".to_string()));
    assert!(took >= ms(4900) && took < ms(9000), "took {took:?}");
}

#[test]
fn split_dns_a_slow_first_server_that_knows_the_name_wins_over_the_no_such_host_of_the_second() {
    // "corp.test" is known to the first server only. It answers after 1.5 s. The second server says "no such host" at once.
    let (corp, public) = (both(Act::Delay(1500), 1), both(Act::Nx, 2));
    let (r, took) = look(&[&corp, &public], "corp.test");
    assert_eq!(r.unwrap().0, vec![corp.v4(), corp.v6()]);
    assert!(took >= ms(1400) && took < ms(2500), "took {took:?}");
}

#[test]
fn split_dns_the_no_such_host_of_the_first_server_stays() {
    // The other way round: only the second server knows the name. The first one says "no such host" at once, as before.
    let (public, corp) = (both(Act::Nx, 1), both(Act::Answer, 2));
    let (r, took) = look(&[&public, &corp], "corp.test");
    assert_eq!(r, Err("no such host: corp.test".to_string()));
    assert!(took < ms(500));
    assert_eq!(corp.seen.load(Relaxed), 0);
}

#[test]
fn split_dns_a_first_server_that_fails_hands_over_to_the_second() {
    for act in [Act::Servfail, Act::Garbage, Act::WrongId] {
        let (broken, corp) = (both(act, 1), both(Act::Answer, 2));
        let (r, took) = look(&[&broken, &corp], "corp.test");
        assert_eq!(r.unwrap().0, vec![corp.v4(), corp.v6()]);
        assert!(took < ms(500));
    }
}

#[test]
fn a_slow_first_server_that_says_no_such_host_loses_to_a_fast_second_server_with_addresses() {
    // The servers disagree and the first one is slower than `HEDGE`. The addresses win. This is the one case where the answer differs from the
    // servers one after the other. It is written down here so that a change of it is a decision.
    let (slow_nx, good) = (both(Act::SlowNx(1500), 1), both(Act::Answer, 2));
    let (r, took) = look(&[&slow_nx, &good], "a.test");
    assert_eq!(r.unwrap().0, vec![good.v4(), good.v6()]);
    assert!(took < ms(1500), "took {took:?}");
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
fn a_server_that_was_silent_for_a_whole_timeout_gets_no_hedge_time_for_a_while() {
    let (silent, good) = (both(Act::Drop, 1), both(Act::Answer, 2));
    let (h, servers) = (health(), [silent.addr, good.addr]);
    let t = Instant::now();
    assert_eq!(lookup(h, &servers, "a.test").unwrap().0, vec![good.v4(), good.v6()]); // pays the hedge time once
    assert!(t.elapsed() >= ms(900));
    // The thread that listens to the silent server ends after `TIMEOUT` and writes it down.
    while h.lock().unwrap().until.is_empty() {
        assert!(t.elapsed() < ms(8000), "the silent server was not written down");
        std::thread::sleep(ms(50));
    }
    let before = silent.seen.load(Relaxed);
    let t = Instant::now();
    assert_eq!(lookup(h, &servers, "b.test").unwrap().0, vec![good.v4(), good.v6()]);
    assert!(t.elapsed() < ms(500), "the second name took {:?}", t.elapsed());
    assert_eq!(silent.seen.load(Relaxed), before + 2); // the first server is still asked first, and still gets both questions
    assert_eq!(h.lock().unwrap().until.len(), 1);
}

#[test]
fn a_slow_server_is_not_written_down_as_silent() {
    let (slow, good) = (both(Act::Delay(2500), 1), both(Act::Answer, 2));
    let (h, servers) = (health(), [slow.addr, good.addr]);
    assert_eq!(lookup(h, &servers, "a.test").unwrap().0, vec![good.v4(), good.v6()]);
    std::thread::sleep(ms(3000)); // its late answer has come by now
    assert!(h.lock().unwrap().until.is_empty());
}

#[test]
fn the_memory_marks_expires_and_follows_the_server_list() {
    let (a, b, c): (SocketAddr, SocketAddr, SocketAddr) = ("127.0.0.1:1".parse().unwrap(), "127.0.0.1:2".parse().unwrap(), "127.0.0.1:3".parse().unwrap());
    let (now, mut m) = (Instant::now(), Silent::new());
    assert_eq!(m.flags(&[a, b, c], now), [false, false, false]);
    m.mark(&[a, b, c], b, now);
    assert_eq!(m.flags(&[a, b, c], now + ms(1)), [false, true, false]);
    assert_eq!(m.flags(&[a, b, c], now + SILENT_FOR + ms(1)), [false, false, false]); // the memory ends
    m.mark(&[a, b, c], a, now);
    m.clear(a); // a answered
    assert_eq!(m.flags(&[a, b, c], now + ms(1)), [false, false, false]);
    m.mark(&[a, b, c], a, now);
    assert_eq!(m.flags(&[b, a], now + ms(1)), [false, false]); // another list: the memory is gone
    assert!(m.until.is_empty());
    m.mark(&[a, b, c], a, now); // a late mark for an old list is dropped
    assert!(m.until.is_empty());
}

#[test]
fn a_cold_aaaa_a_little_after_the_a_answer_is_kept() {
    // A takes 100 ms, AAAA 250 ms. The first answer took 100 ms, so the other family gets 200 ms more. A fixed 50 ms would drop the IPv6 addresses.
    let s = fake(Act::Delay(100), Act::Delay(250), 1);
    let (r, _) = look(&[&s], "a.test");
    assert_eq!(r.unwrap().0, vec![s.v4(), s.v6()]);
}

#[test]
fn a_forged_answer_from_another_port_or_address_is_ignored() {
    // The right ID and the right question, from a socket that the client did not ask. The kernel drops it. The real answer comes 150 ms later.
    let s = both(Act::Forge, 1);
    let (r, _) = look(&[&s], "a.test");
    assert_eq!(r.unwrap().0, vec![s.v4(), s.v6()]);
}

#[test]
fn wrong_and_forged_answers_of_one_server_never_beat_the_real_answer_of_another() {
    for act in [Act::WrongId, Act::WrongQuestion, Act::Garbage] {
        let (bad, good) = (both(act, 1), both(Act::Delay(300), 2));
        let (r, _) = look(&[&bad, &good], "a.test");
        let addrs = r.unwrap().0;
        assert!(addrs.iter().all(|a| *a == good.v4() || *a == good.v6()), "{addrs:?}");
    }
}

#[test]
fn a_late_answer_of_the_first_server_changes_nothing() {
    let (slow, fast) = (both(Act::Delay(1500), 1), both(Act::Answer, 2));
    let (h, servers) = (health(), [slow.addr, fast.addr]);
    let t = Instant::now();
    // Both servers know the name and say different things. The second one answers first, after the hedge time.
    assert_eq!(lookup(h, &servers, "a.test").unwrap().0, vec![fast.v4(), fast.v6()]);
    std::thread::sleep(ms(1700).saturating_sub(t.elapsed())); // the late answer arrives where nobody listens any more
    assert!(h.lock().unwrap().until.is_empty());
}

#[test]
fn an_ipv6_server_address_works() {
    let Some(s) = fake_on("::1", Act::Answer, Act::Answer, 1) else { return }; // no IPv6 loopback here
    assert_eq!(look(&[&s], "a.test").0.unwrap().0, vec![s.v4(), s.v6()]);
    let t = fake_on("::1", Act::Truncate, Act::Truncate, 2).unwrap();
    assert_eq!(look(&[&t], "a.test").0.unwrap().0, vec![t.v4(), t.v6()]); // TCP over IPv6
    let (silent, good) = (fake_on("::1", Act::Drop, Act::Drop, 3).unwrap(), both(Act::Answer, 4));
    assert_eq!(look(&[&silent, &good], "a.test").0.unwrap().0, vec![good.v4(), good.v6()]); // a mix of the two families
}

#[test]
fn a_server_that_answers_garbage_gives_an_error_and_no_hang() {
    let bad = both(Act::Garbage, 1);
    let (r, took) = look(&[&bad], "a.test");
    assert!(r.is_err());
    assert!(took < ms(1000));
}

#[test]
fn when_all_servers_are_dead_the_error_comes_no_later_than_before() {
    // Before: 10 s for one silent server, 20 s for two (each server: 2 tries of 5 s, one after the other).
    let one = both(Act::Drop, 1);
    let two = (both(Act::Drop, 2), both(Act::Drop, 3));
    let hedged = std::thread::spawn(move || look(&[&two.0, &two.1], "a.test"));
    let (r, took) = look(&[&one], "a.test");
    assert!(r.is_err());
    assert!(took >= ms(9900) && took < ms(10900), "one server took {took:?}"); // 10.3 s on the old code, in the same run
    let (r, took) = hedged.join().unwrap();
    assert!(r.is_err());
    assert!(took < ms(13000), "two servers took {took:?}");
}

/// A fake server of the random test: what it does, and which addresses count as correct.
struct Plan {
    fake: Fake,
    acts: [Act; 2],
}

fn kind(n: u64, delay: u64) -> Act {
    match n % 10 {
        0 | 1 => Act::Answer,
        2 => Act::Delay(delay),
        3 => Act::Drop,
        4 => Act::Servfail,
        5 => Act::Garbage,
        6 => Act::WrongId,
        7 => Act::WrongQuestion,
        8 => Act::Truncate,
        _ => Act::Nx,
    }
}

#[test]
fn random_servers_give_an_answer_that_a_good_server_gave_or_an_error() {
    let cases: Vec<_> = (1..=100u64)
        .map(|seed| {
            std::thread::spawn(move || {
                let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
                let mut next = move || {
                    state ^= state >> 12;
                    state ^= state << 25;
                    state ^= state >> 27;
                    state.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11
                };
                let count = 2 + next() % 2;
                let plans: Vec<Plan> = (1..=count)
                    .map(|n| {
                        let acts = [kind(next(), next() % 2500), kind(next(), next() % 2500)];
                        Plan { fake: fake(acts[0], acts[1], n as u8), acts }
                    })
                    .collect();
                let servers: Vec<&Fake> = plans.iter().map(|p| &p.fake).collect();
                let (r, took) = look(&servers, "r.test");
                let good = |a: Act| matches!(a, Act::Answer | Act::Delay(_) | Act::Truncate | Act::Forge);
                let nx = plans.iter().any(|p| p.acts.iter().any(|a| matches!(a, Act::Nx)));
                match &r {
                    Ok((addrs, _)) => {
                        assert!(!addrs.is_empty(), "seed {seed}");
                        for ip in addrs {
                            let given = plans.iter().any(|p| (ip == &p.fake.v4() && good(p.acts[0])) || (ip == &p.fake.v6() && good(p.acts[1])));
                            assert!(given, "seed {seed}: {ip} came from no good server");
                        }
                    }
                    Err(e) if e.starts_with("no such host") => {
                        // A server said it. Then no earlier server could give addresses for that question: as with servers one after the other.
                        // A packet with an unknown ID cannot be given to one question, so it ends the try of the server for both questions.
                        let can = |p: &Plan, q: usize| good(p.acts[q]) && !p.acts.iter().any(|a| matches!(a, Act::WrongId));
                        let said = (0..2).any(|q| (0..plans.len()).any(|k| matches!(plans[k].acts[q], Act::Nx) && !plans[..k].iter().any(|p| can(p, q))));
                        assert!(nx && said, "seed {seed}: {e}: {:?}", plans.iter().map(|p| p.acts).collect::<Vec<_>>());
                    }
                    Err(_) => {}
                }
                // The first server answers both questions at once: the answer is its own, as before.
                if matches!(plans[0].acts, [Act::Answer, Act::Answer]) {
                    assert_eq!(r.as_ref().map(|x| x.0.clone()), Ok(vec![plans[0].fake.v4(), plans[0].fake.v6()]), "seed {seed}");
                }
                assert!(took < ms(15000), "seed {seed} took {took:?}");
            })
        })
        .collect();
    for c in cases {
        c.join().unwrap();
    }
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
