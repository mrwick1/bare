//! A verified chain names the peer certificate that signed the leaf, for the CRL check.

use crate::{trust_store, verify};

const YE1: &[u8] = include_bytes!("../../../tools/fixtures/x509/crl/ye1.der");
const LEAF: &[u8] = include_bytes!("../../../tools/fixtures/x509/crl/revoked-leaf.der");
/// Root YE, cross-signed by ISRG Root X2. Here it is the trust anchor.
const ROOT: &[u8] = include_bytes!("../../../tools/fixtures/x509/crl/root-ye-x2.der");
const NOW: i64 = 1_798_070_400;

#[test]
fn verified_chain_names_the_leaf_issuer() {
    let roots = trust_store::from_der(&[ROOT.to_vec()]).unwrap();
    let peer = verify::verify_server_chain(&[LEAF, YE1], &roots, "revoked.badssl.com", NOW).unwrap();
    assert_eq!(peer.leaf_issuer(), Some(YE1));
}

#[test]
fn anchor_signed_leaf_has_no_peer_issuer() {
    let roots = trust_store::from_der(&[YE1.to_vec()]).unwrap();
    let peer = verify::verify_server_chain(&[LEAF], &roots, "revoked.badssl.com", NOW).unwrap();
    assert_eq!(peer.leaf_issuer(), None);
}
