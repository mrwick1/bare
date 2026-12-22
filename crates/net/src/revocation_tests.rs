//! The CRL check of a verified leaf: fetch once, cache, refuse a revoked leaf, soft fail.

use crate::revocation::Lists;
use bare_tls::x509;
use std::sync::atomic::{AtomicUsize, Ordering};

const CRL: &[u8] = include_bytes!("../../../tools/fixtures/x509/crl/ye1-39.crl");
const YE1: &[u8] = include_bytes!("../../../tools/fixtures/x509/crl/ye1.der");
const LEAF: &[u8] = include_bytes!("../../../tools/fixtures/x509/crl/revoked-leaf.der");
const NOW: i64 = 1_798_070_400;

static FETCHES: AtomicUsize = AtomicUsize::new(0);

fn shard(url: &str) -> Option<Vec<u8>> {
    assert_eq!(url, "http://ye1.c.lencr.org/39.crl");
    FETCHES.fetch_add(1, Ordering::SeqCst);
    Some(CRL.to_vec())
}

#[test]
fn revoked_leaf_fails_and_the_list_is_fetched_once() {
    let lists: &'static Lists = Box::leak(Box::default());
    let (leaf, ye1) = (x509::parse(LEAF).unwrap(), x509::parse(YE1).unwrap());
    assert!(lists.check(&leaf, &ye1, NOW, shard).is_err());
    assert!(lists.check(&leaf, &ye1, NOW, shard).is_err());
    assert_eq!(FETCHES.load(Ordering::SeqCst), 1);
    // The intermediate is not on the list.
    assert!(lists.check(&ye1, &ye1, NOW, shard).is_ok());
}

#[test]
fn a_failed_fetch_or_a_bad_list_lets_the_page_load() {
    let lists: &'static Lists = Box::leak(Box::default());
    let (leaf, ye1) = (x509::parse(LEAF).unwrap(), x509::parse(YE1).unwrap());
    assert!(lists.check(&leaf, &ye1, NOW, |_| None).is_ok());
    assert!(lists.check(&leaf, &ye1, NOW, |_| Some(b"not a crl".to_vec())).is_ok());
    // The wrong issuer: the signature does not verify, so the list is not used.
    assert!(lists.check(&leaf, &leaf, NOW, |_| Some(CRL.to_vec())).is_ok());
}
