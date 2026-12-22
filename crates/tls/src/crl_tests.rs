//! CRL parse and signature checks against a real Let's Encrypt shard (YE1, shard 39).

use crate::crl::{self, Error};
use crate::x509;

const CRL: &[u8] = include_bytes!("../../../tools/fixtures/x509/crl/ye1-39.crl");
const YE1: &[u8] = include_bytes!("../../../tools/fixtures/x509/crl/ye1.der");
const LEAF: &[u8] = include_bytes!("../../../tools/fixtures/x509/crl/revoked-leaf.der");
const URL: &str = "http://ye1.c.lencr.org/39.crl";
/// 2026-12-24T00:00:00Z: between thisUpdate and nextUpdate of the fixture.
const NOW: i64 = 1_798_070_400;

#[test]
fn distribution_point_of_the_leaf() {
    let leaf = x509::parse(LEAF).unwrap();
    assert_eq!(crl::distribution_point(&leaf), Some(URL));
}

#[test]
fn real_shard_parses_and_lists_the_revoked_leaf() {
    let ye1 = x509::parse(YE1).unwrap();
    let leaf = x509::parse(LEAF).unwrap();
    let list = crl::parse(CRL, &ye1, URL, NOW).unwrap();
    assert_eq!(list.len(), 3287);
    assert!(list.is_revoked(leaf.serial));
    assert!(!list.is_revoked(ye1.serial));
    assert!(list.this_update < NOW && NOW < list.next_update);
}

#[test]
fn a_changed_byte_breaks_the_signature() {
    let ye1 = x509::parse(YE1).unwrap();
    let mut bad = CRL.to_vec();
    // A byte inside the last revoked serial (the TBS ends before the signature algorithm).
    let i = CRL.len() - 200;
    bad[i] ^= 1;
    assert!(matches!(crl::parse(&bad, &ye1, URL, NOW), Err(Error::BadSignature | Error::Der(_))));
}

#[test]
fn wrong_issuer_shard_or_time_fails() {
    let ye1 = x509::parse(YE1).unwrap();
    let leaf = x509::parse(LEAF).unwrap();
    assert_eq!(crl::parse(CRL, &leaf, URL, NOW).err(), Some(Error::Issuer));
    assert_eq!(crl::parse(CRL, &ye1, "http://ye1.c.lencr.org/40.crl", NOW).err(), Some(Error::Shard));
    assert_eq!(crl::parse(CRL, &ye1, URL, NOW + 30 * 86400).err(), Some(Error::Stale));
}
