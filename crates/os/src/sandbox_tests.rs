//! Landlock: a thread that limits itself can read only the paths it allowed.
//! Landlock applies to the calling thread and its later children, so other tests are not touched.

use crate::sandbox;
use std::fs;

#[test]
fn a_restricted_thread_reads_only_allowed_paths() {
    let root = std::env::temp_dir().join(format!("bare-sandbox-{}", std::process::id()));
    let (open, shut, out) = (root.join("open"), root.join("shut"), root.join("out"));
    for d in [&open, &shut, &out] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(open.join("a.txt"), "yes").unwrap();
    fs::write(shut.join("secret.txt"), "no").unwrap();
    let (o, s, w) = (open.clone(), shut.clone(), out.clone());
    let r = std::thread::spawn(move || {
        let abi = sandbox::landlock(&[o.as_path()], &[w.as_path()]).expect("landlock");
        (
            abi,
            fs::read_to_string(o.join("a.txt")).ok(),
            fs::read_to_string(s.join("secret.txt")).map_err(|e| e.kind()),
            fs::write(w.join("b.txt"), "w").is_ok(),
            fs::write(o.join("c.txt"), "w").is_ok(),
        )
    })
    .join()
    .unwrap();
    let _ = fs::remove_dir_all(&root);
    assert!(r.0 >= 1);
    assert_eq!(r.1.as_deref(), Some("yes"));
    assert_eq!(r.2, Err(std::io::ErrorKind::PermissionDenied));
    assert!(r.3, "the write path is writable");
    assert!(!r.4, "a read path is not writable");
}
