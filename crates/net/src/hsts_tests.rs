//! Tests of HTTP Strict Transport Security (`hsts.rs`, RFC 6797) and of the upgrade in the client.

use crate::hsts::Hsts;
use crate::http::{Client, Request};
use bare_url::Url;

const NOW: u64 = 1_800_000_000;

#[test]
fn a_header_marks_the_host_until_it_expires() {
    let mut h = Hsts::default();
    h.note("example.com", "max-age=100", NOW);
    assert!(h.wants_https("example.com", NOW));
    assert!(h.wants_https("EXAMPLE.com", NOW + 99));
    assert!(!h.wants_https("example.com", NOW + 100));
    assert!(!h.wants_https("www.example.com", NOW), "no includeSubDomains");
}

#[test]
fn include_subdomains_covers_the_subdomains() {
    let mut h = Hsts::default();
    h.note("example.com", "max-age=\"100\"; IncludeSubDomains", NOW);
    assert!(h.wants_https("a.b.example.com", NOW));
    assert!(!h.wants_https("notexample.com", NOW));
}

#[test]
fn max_age_zero_removes_the_host() {
    let mut h = Hsts::default();
    h.note("example.com", "max-age=100", NOW);
    h.note("example.com", "max-age=0", NOW);
    assert!(!h.wants_https("example.com", NOW));
}

#[test]
fn bad_headers_and_ip_hosts_are_ignored() {
    let mut h = Hsts::default();
    for bad in ["includeSubDomains", "max-age=abc", "max-age=1, max-age=2", "max-age=1; max-age=2", ""] {
        h.note("example.com", bad, NOW);
        assert!(!h.wants_https("example.com", NOW), "{bad:?}");
    }
    h.note("127.0.0.1", "max-age=100", NOW);
    h.note("[::1]", "max-age=100", NOW);
    assert!(!h.wants_https("127.0.0.1", NOW) && !h.wants_https("[::1]", NOW));
}

#[test]
fn the_client_sends_an_hsts_host_to_https_without_a_request() {
    let mut c = Client::new();
    c.note_hsts("hsts.test", "max-age=1000; includeSubDomains");
    for (from, to) in [("http://hsts.test/a?b=1", "https://hsts.test/a?b=1"), ("http://www.hsts.test:8080/", "https://www.hsts.test:8080/")] {
        let url = Url::parse(from).unwrap();
        let r = c.send_once(&Request::get(&url), 1024).unwrap();
        assert_eq!((r.status, r.header("location")), (307, Some(to)), "{from}");
    }
    // A fork shares the hosts.
    let mut f = c.fork();
    let url = Url::parse("http://hsts.test/").unwrap();
    assert_eq!(f.send_once(&Request::get(&url), 1024).unwrap().status, 307);
}

#[test]
fn the_preload_list_marks_its_hosts() {
    let h = Hsts::default();
    // From Chromium's list: github.com and the dev TLD with subdomains, gmail.com without.
    for host in ["github.com", "gist.github.com", "web.dev", "a.b.app", "gmail.com", "WIKIPEDIA.org", "en.wikipedia.org"] {
        assert!(h.wants_https(host, NOW), "{host}");
    }
    for host in ["mail.gmail.com", "example.com", "com", "hubgithub.com", "badssl.com", "127.0.0.1", ""] {
        assert!(!h.wants_https(host, NOW), "{host}");
    }
}

#[test]
fn every_block_of_the_preload_table_is_sorted() {
    let keys = crate::hsts::preload_keys();
    assert_eq!(keys.len(), 98_069);
    assert!(keys.windows(2).all(|w| w[0] < w[1]));
}
