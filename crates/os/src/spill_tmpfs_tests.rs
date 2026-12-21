use super::{pick, ram_backed};
use std::path::{Path, PathBuf};

#[test]
fn dev_shm_is_ram_backed() {
    if Path::new("/dev/shm").is_dir() {
        assert!(ram_backed(Path::new("/dev/shm")));
    }
}

#[test]
fn a_disk_directory_is_not_ram_backed() {
    let disk = crate::cache_dir().into_iter().chain(["/data", "/var/tmp"].map(PathBuf::from)).find(|p| p.is_dir() && !ram_backed(p));
    assert!(disk.is_some(), "the machine has no directory on disk to test");
    assert!(!ram_backed(Path::new("/nonexistent-dir-for-bare-test")));
}

#[test]
fn pick_prefers_a_directory_that_is_not_ram_backed() {
    let Some(disk) = ["/data", "/var/tmp"].map(PathBuf::from).into_iter().find(|p| p.is_dir() && !ram_backed(p)) else { return };
    if !Path::new("/dev/shm").is_dir() {
        return;
    }
    assert_eq!(pick(Some("/dev/shm".into()), disk.clone()), disk);
    assert_eq!(pick(Some(disk.clone()), "/dev/shm".into()), disk);
    assert_eq!(pick(Some("/dev/shm".into()), "/dev/shm".into()), Path::new("/dev/shm"));
}
