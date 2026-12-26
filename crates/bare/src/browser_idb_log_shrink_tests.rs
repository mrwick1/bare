//! The pending buffer of an IndexedDB log gives back its memory after a flush: a large burst of commits does not keep its
//! capacity for the life of the page.

use super::*;

fn log(name: &str, check: u64) -> Log {
    let dir = std::env::temp_dir().join(format!("bare-idb-shrink-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let disk = Arc::new(Disk { dir: dir.clone(), rev: AtomicU64::new(0), closed: std::sync::RwLock::new(false) });
    let path = dir.join("origin.log");
    Log { disk, origin: "https://web.example".into(), path, txs: HashMap::new(), pending: Vec::new(), puts: Vec::new(), len: 0, file: None, unsynced: false, check, failed: false }
}

fn burst(l: &mut Log) {
    let payload = vec![7u8; 4 << 20];
    l.frame(&payload);
    assert!(l.pending.capacity() >= 4 << 20);
}

#[test]
fn append_gives_back_the_pending_capacity() {
    let mut l = log("append", u64::MAX);
    burst(&mut l);
    l.flush(&mut HashMap::new(), false, false);
    assert!(!l.failed);
    assert!(l.pending.is_empty());
    assert!(l.pending.capacity() <= 64 << 10, "capacity {}", l.pending.capacity());
}

#[test]
fn snapshot_gives_back_the_pending_capacity() {
    let mut l = log("snapshot", 0);
    burst(&mut l);
    l.flush(&mut HashMap::new(), false, false);
    assert!(!l.failed);
    assert!(l.pending.is_empty());
    assert!(l.pending.capacity() <= 64 << 10, "capacity {}", l.pending.capacity());
}
