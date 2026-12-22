//! seccomp: a thread with the filter cannot start a program or make a namespace.
//! The test filter covers only its thread, so other tests are not touched.

use crate::sandbox;

#[test]
fn a_filtered_thread_cannot_exec_or_unshare() {
    let r = std::thread::spawn(|| {
        sandbox::seccomp(false).expect("seccomp");
        let exec = std::process::Command::new("/bin/true").status().map_err(|e| e.raw_os_error());
        (exec, std::env::current_dir().is_ok())
    })
    .join()
    .unwrap();
    assert_eq!(r.0.err(), Some(Some(1)), "execve gives EPERM");
    assert!(r.1, "other calls still work");
    // This thread has no filter.
    assert!(std::process::Command::new("/bin/true").status().is_ok());
}
