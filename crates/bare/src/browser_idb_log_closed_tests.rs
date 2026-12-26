//! A closed `Disk` (the owner of the profile ended and freed the lock): no log writes any more, also a log that a thread still holds.

use super::*;

#[test]
fn a_log_writes_nothing_after_the_disk_closed() {
    let dir = std::env::temp_dir().join(format!("bare-idb-closed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let disk = Disk::new(&dir);
    let path = dir.join("idb").join("origin.log");
    let mut l = Log { disk: disk.clone(), origin: "https://web.example".into(), path: path.clone(), txs: HashMap::new(), pending: Vec::new(), puts: Vec::new(), len: 0, file: None, unsynced: false, check: u64::MAX, failed: false };
    l.frame(b"first");
    l.flush(&mut HashMap::new(), false, true);
    let before = std::fs::metadata(&path).unwrap().len();
    assert!(before > 0);
    disk.close();
    l.frame(b"after the close");
    l.flush(&mut HashMap::new(), false, true);
    assert_eq!(std::fs::metadata(&path).unwrap().len(), before, "a closed disk writes nothing");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn close_waits_for_a_write_that_runs() {
    let dir = std::env::temp_dir().join(format!("bare-idb-closed-wait-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let disk = Disk::new(&dir);
    // A reader of the gate stands for a log in the middle of a write: `close` does not finish before it ends.
    let gate = disk.closed.read().unwrap();
    let d2 = disk.clone();
    let closer = std::thread::spawn(move || d2.close());
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(!closer.is_finished(), "close returned while a write was running");
    drop(gate);
    closer.join().unwrap();
    assert!(*disk.closed.read().unwrap());
    let _ = std::fs::remove_dir_all(dir);
}
