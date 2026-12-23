//! The address classes of the call thread's filter.

use bare_rtc::filter::{Class, Filter, class};

fn c(s: &str) -> Class {
    class(s.parse().unwrap())
}

#[test]
fn refused_addresses() {
    for a in [
        "127.0.0.1",
        "169.254.169.254",
        "0.0.0.0",
        "224.0.0.251",
        "255.255.255.255",
        "::1",
        "::",
        "fe80::1",
        "ff02::fb",
        "::ffff:127.0.0.1",
        "::ffff:169.254.169.254",
    ] {
        assert_eq!(c(a), Class::Refused, "{a}");
    }
}

#[test]
fn private_addresses() {
    for a in [
        "10.1.2.3",
        "172.16.0.1",
        "192.168.1.10",
        "100.64.0.1",
        "100.127.255.254",
        "fc00::1",
        "fd12::1",
        "::ffff:192.168.1.10",
    ] {
        assert_eq!(c(a), Class::Private, "{a}");
    }
}

#[test]
fn public_addresses() {
    for a in [
        "8.8.8.8",
        "100.128.0.1",
        "100.63.255.255",
        "52.112.0.1",
        "2001:4860::8888",
    ] {
        assert_eq!(c(a), Class::Public, "{a}");
    }
}

#[test]
fn private_addresses_pass_only_after_permission() {
    let ip = "192.168.1.10".parse().unwrap();
    assert!(!Filter::default().allows(ip));
    assert!(
        Filter {
            permitted: true,
            ..Filter::default()
        }
        .allows(ip)
    );
    assert!(
        !Filter {
            permitted: true,
            ..Filter::default()
        }
        .allows("127.0.0.1".parse().unwrap())
    );
}
