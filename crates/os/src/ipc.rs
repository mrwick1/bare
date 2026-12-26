//! A process that serves several clients: a working folder for each client thread.
//!
//! Linux only. Another system gives an error, and the server there never serves more than one client.

use std::{io, path::Path};

/// Make the calling thread's working folder its own, and enter `dir`. After this the folder of the thread is not the folder of the
/// process: no other thread sees `dir`. A thread that this thread starts later shares the folder of this thread; a thread that
/// exists already (a pool thread) keeps its own.
pub fn own_folder(dir: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        let r = own_folder_linux(dir);
        OWN.with(|o| o.set(r.is_ok()));
        r
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = dir;
        Err(io::Error::new(io::ErrorKind::Unsupported, "a working folder for each client needs Linux"))
    }
}

thread_local! {
    /// Set on a thread that called `own_folder`. A path that this thread keeps for later use must not stay relative: another thread has another folder.
    static OWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the calling thread has its own folder (`own_folder`).
pub fn has_own_folder() -> bool {
    OWN.with(std::cell::Cell::get)
}

/// `p` as an absolute path when this thread has its own folder (`own_folder`), else `p` as it is. Use it for a path that outlives the
/// call or that another thread opens: a download folder, a file that a route serves, a file that an upload reads.
pub fn absolute(p: &Path) -> std::path::PathBuf {
    if OWN.with(std::cell::Cell::get) { std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()) } else { p.to_path_buf() }
}

#[cfg(target_os = "linux")]
fn own_folder_linux(dir: &Path) -> io::Result<()> {
    {
        unsafe extern "C" {
            fn unshare(flags: i32) -> i32;
        }
        const CLONE_FS: i32 = 0x200;
        // SAFETY: `unshare` takes flags only. It changes the file-system attributes (root, folder, umask) of the calling thread.
        if unsafe { unshare(CLONE_FS) } != 0 {
            return Err(io::Error::last_os_error());
        }
        std::env::set_current_dir(dir)
    }
}

/// The user id of the process on the other end of a Unix socket (`SO_PEERCRED`). The kernel fills it in: the peer cannot change it.
#[cfg(unix)]
pub fn peer_uid(s: &std::os::unix::net::UnixStream) -> io::Result<u32> {
    use std::os::fd::AsRawFd;
    #[repr(C)]
    struct Cred {
        pid: i32,
        uid: u32,
        gid: u32,
    }
    unsafe extern "C" {
        fn getsockopt(fd: i32, level: i32, name: i32, value: *mut Cred, len: *mut u32) -> i32;
    }
    const SOL_SOCKET: i32 = 1;
    const SO_PEERCRED: i32 = 17;
    let mut c = Cred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<Cred>() as u32;
    // SAFETY: `c` and `len` live for the call, and `len` is the size of `c`.
    if unsafe { getsockopt(s.as_raw_fd(), SOL_SOCKET, SO_PEERCRED, &mut c, &mut len) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(c.uid)
}

/// The effective user id of this process.
#[cfg(unix)]
pub fn euid() -> u32 {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: `geteuid` takes nothing and cannot fail.
    unsafe { geteuid() }
}

/// Make `cmd` start in a session of its own (`setsid`): the process has no terminal, and a signal to the group of its starter does not reach it.
#[cfg(unix)]
pub fn detach(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    unsafe extern "C" {
        fn setsid() -> i32;
    }
    // SAFETY: `setsid` is async-signal-safe and touches no memory of the process.
    unsafe {
        cmd.pre_exec(|| {
            setsid();
            Ok(())
        });
    }
}

/// The owner of a path and its permission bits, for a folder that must be private.
#[cfg(unix)]
pub fn owner_and_mode(p: &Path) -> io::Result<(u32, u32)> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(p)?;
    Ok((m.uid(), m.mode() & 0o7777))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn a_thread_has_its_own_folder_and_the_process_keeps_its_own() {
        let root = std::env::temp_dir().join(format!("bare-os-folder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let before = std::env::current_dir().unwrap();
        let dir = root.clone();
        let inside = std::thread::spawn(move || {
            super::own_folder(&dir).unwrap();
            std::fs::write("here.txt", "x").unwrap();
            std::env::current_dir().unwrap()
        })
        .join()
        .unwrap();
        assert_eq!(inside, std::fs::canonicalize(&root).unwrap());
        assert_eq!(std::env::current_dir().unwrap(), before);
        assert!(root.join("here.txt").exists() && !before.join("here.txt").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(all(test, target_os = "linux"))]
mod peer_tests {
    #[test]
    fn the_peer_of_a_socket_pair_is_this_user() {
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        assert_eq!(super::peer_uid(&a).unwrap(), super::euid());
    }
}
