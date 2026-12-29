use bare_rtc::filter::Filter;

#[test]
fn a_local_test_grant_allows_only_loopback_peers() {
    let local = Filter { loopback: true, permitted: true, ..Filter::default() };
    let loopback = "127.0.0.1".parse().unwrap();
    assert!(local.allows(loopback));
    assert!(!Filter::default().allows(loopback));
    assert!(!Filter { permitted: false, ..local }.allows(loopback));
    for address in ["169.254.169.254", "192.168.1.1", "8.8.8.8", "::1", "::ffff:127.0.0.1"] {
        assert!(!local.allows(address.parse().unwrap()), "{address}");
    }
}
