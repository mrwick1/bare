//! The CRL disk store: a restart reads the shard from disk, and a changed file is not trusted.

use crate::revocation::Lists;
use bare_tls::x509;

const CRL: &[u8] = include_bytes!("../../../tools/fixtures/x509/crl/ye1-39.crl");
const YE1: &[u8] = include_bytes!("../../../tools/fixtures/x509/crl/ye1.der");
const LEAF: &[u8] = include_bytes!("../../../tools/fixtures/x509/crl/revoked-leaf.der");
const NOW: i64 = 1_798_070_400;

fn lists(dir: &std::path::Path) -> &'static Lists {
    let l: &'static Lists = Box::leak(Box::default());
    l.use_dir(dir.to_path_buf());
    l
}

#[test]
fn a_restart_reads_the_shard_from_disk() {
    let dir = std::env::temp_dir().join(format!("bare-crl-disk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (leaf, ye1) = (x509::parse(LEAF).unwrap(), x509::parse(YE1).unwrap());
    assert!(lists(&dir).check(&leaf, &ye1, NOW, |_| Some(CRL.to_vec())).is_err());
    // A new process: no network, the list comes from disk.
    assert!(lists(&dir).check(&leaf, &ye1, NOW, |_| None).is_err());
    // A changed file does not verify. The fetch fails too, so the check soft-fails.
    let file = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
    let mut bytes = std::fs::read(&file).unwrap();
    let i = bytes.len() - 200;
    bytes[i] ^= 1;
    std::fs::write(&file, bytes).unwrap();
    assert!(lists(&dir).check(&leaf, &ye1, NOW, |_| None).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}
