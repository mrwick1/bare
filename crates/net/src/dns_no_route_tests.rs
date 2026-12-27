//! A name with both address families on a machine that has no way to one of them.

use super::tests::{record, reply};
use super::*;

/// The AAAA answer comes at once, the A answer 300 ms later (more than `GRACE`). No packet can go to the IPv6 address, so the page needs the
/// other one: `fe80::1` with no interface has no route on any machine.
#[test]
fn addresses_with_no_route_do_not_end_the_wait_for_the_other_family() {
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = udp.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let mut late = None;
        for _ in 0..2 {
            let mut buf = [0u8; 512];
            let (n, from) = udp.recv_from(&mut buf).unwrap();
            let (_, pos) = read_name(&buf[..n], 12).unwrap();
            if u16::from_be_bytes([buf[pos], buf[pos + 1]]) == TYPE_A {
                late = Some((reply(&buf[..n], 0, &record(&[0xC0, 12], TYPE_A, 300, &[10, 0, 0, 1]), 1), from));
            } else {
                let ip = "fe80::1".parse::<Ipv6Addr>().unwrap();
                udp.send_to(&reply(&buf[..n], 0, &record(&[0xC0, 12], TYPE_AAAA, 300, &ip.octets()), 1), from).unwrap();
            }
        }
        std::thread::sleep(Duration::from_millis(300));
        let (r, from) = late.unwrap();
        let _ = udp.send_to(&r, from);
    });
    let health = Box::leak(Box::new(Mutex::new(Silent::new())));
    let (addrs, _) = lookup(health, &[addr], "a.test").unwrap();
    assert_eq!(addrs, ["10.0.0.1".parse::<IpAddr>().unwrap(), "fe80::1".parse().unwrap()]);
    server.join().unwrap();
}
