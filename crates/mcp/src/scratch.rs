//! The temp folders of this server are `bare-mcp-<pid>-<what>` in the temp dir: a capture folder for each call, `-shots` and the default
//! `-downloads`. A folder that the user names (`downloads_dir`) is never touched. At the end of input the server removes all folders of its
//! own pid, with the pictures and the downloads in them: nobody can read them after the client is gone. At start it removes the folders of
//! a pid that is dead and of this user (a server that was killed). Windows has no check for a dead pid: it removes only at the end of input.
use std::path::Path;

/// The pid in `bare-mcp-<pid>-<rest>`.
fn pid_of(name: &str) -> Option<u32> {
    let (pid, _) = name.strip_prefix("bare-mcp-")?.split_once('-')?;
    pid.parse().ok()
}

fn each_folder(dir: &Path, mut f: impl FnMut(u32, &Path)) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if let Some(pid) = e.file_name().to_str().and_then(pid_of) {
            f(pid, &e.path());
        }
    }
}

/// Remove the folders of this process.
pub fn remove_own() {
    each_folder(&std::env::temp_dir(), |pid, p| {
        if pid == std::process::id() {
            let _ = std::fs::remove_dir_all(p);
        }
    });
}

/// Remove the folders of one client of this process: `bare-mcp-<pid>-<tag>...`.
pub fn remove_client(tag: &str) {
    let prefix = format!("bare-mcp-{}-{tag}", std::process::id());
    for e in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        if e.file_name().to_str().is_some_and(|n| n.starts_with(&prefix)) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Remove the folders of a dead pid that this user owns.
#[cfg(unix)]
pub fn remove_stale() {
    use std::os::unix::fs::MetadataExt;
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
        fn geteuid() -> u32;
    }
    // SAFETY: signal 0 only checks that the pid exists. `geteuid` takes no argument.
    let me = unsafe { geteuid() };
    each_folder(&std::env::temp_dir(), |pid, p| {
        let dead = i32::try_from(pid).is_ok_and(|n| n > 0 && unsafe { kill(n, 0) } == -1 && std::io::Error::last_os_error().raw_os_error() == Some(3));
        let mine = std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.uid() == me);
        if dead && mine {
            let _ = std::fs::remove_dir_all(p);
        }
    });
}

#[cfg(not(unix))]
pub fn remove_stale() {}

/// Give the freed memory of the allocator back to the OS. glibc keeps it in its arenas after a page is gone.
pub fn trim() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: glibc; it takes no pointer and only releases free memory.
        unsafe { malloc_trim(0) };
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pid_of_reads_only_our_names() {
        assert_eq!(super::pid_of("bare-mcp-123-4"), Some(123));
        assert_eq!(super::pid_of("bare-mcp-123-downloads"), Some(123));
        assert_eq!(super::pid_of("bare-mcp-probe-x"), None);
        assert_eq!(super::pid_of("bare-mcp-123"), None);
        assert_eq!(super::pid_of("other-123-4"), None);
    }
}
