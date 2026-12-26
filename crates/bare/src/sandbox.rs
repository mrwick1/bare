//! The sandbox of the window (`docs/internal/design-safety.md`, part 3, option A).
//!
//! [`enter`] limits the whole process before the first page thread starts: Landlock for the files, then seccomp for the
//! system calls. Read: the system folders, the Wayland and D-Bus folder, and the user folders a file upload comes from.
//! Read and write: the data, cache and download folders, `/tmp` and `/dev/shm`. The home folder itself, its hidden folders
//! (`.ssh`, `.gnupg`, `.config`, apart from the fonts and their settings) and all other paths stay closed. `BARE_NO_SANDBOX=1` turns it off.

use std::path::{Path, PathBuf};

/// The folders that the paths depend on.
#[derive(Debug, Default)]
pub struct Dirs {
    pub home: Option<PathBuf>,
    /// `XDG_RUNTIME_DIR`: the Wayland and D-Bus sockets.
    pub runtime: Option<PathBuf>,
    pub data: Option<PathBuf>,
    pub cache: Option<PathBuf>,
    pub profile: Option<PathBuf>,
    /// `XDG_DOWNLOAD_DIR`. `None`: `~/Downloads`.
    pub download: Option<PathBuf>,
    /// The real paths of system files that are links out of `/etc` (`resolv.conf` of systemd-resolved is in `/run`).
    pub links: Vec<PathBuf>,
}

/// The read paths and the read and write paths.
pub fn paths(d: &Dirs) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut read: Vec<PathBuf> = ["/usr", "/etc", "/lib", "/lib64", "/proc", "/sys", "/dev", "/var/cache/fontconfig"].iter().map(PathBuf::from).collect();
    read.extend(d.runtime.clone());
    read.extend(d.links.iter().cloned());
    let home = d.home.as_deref();
    read.extend(home.into_iter().flat_map(|h| ["Documents", "Pictures", "Desktop", "Videos", "Music"].map(|f| h.join(f))));
    // The fonts of the user, and the settings and the cache of `fontconfig` for them.
    read.extend(home.into_iter().flat_map(|h| [".local/share/fonts", ".fonts", ".config/fontconfig", ".fonts.conf", ".cache/fontconfig"].map(|f| h.join(f))));
    let mut write: Vec<PathBuf> = ["/tmp", "/dev/shm"].iter().map(PathBuf::from).collect();
    write.extend([d.data.clone(), d.cache.clone(), d.profile.clone()].into_iter().flatten());
    write.extend(d.download.clone().or_else(|| home.map(|h| h.join("Downloads"))));
    (read, write)
}

/// System files that can be links out of `/etc`. openSUSE links the trust store to `/var/lib/ca-certificates`.
pub const LINKS: [&str; 7] = {
    let pem = bare_os::trust::UNIX_PEM_PATHS;
    ["/etc/resolv.conf", "/etc/hosts", "/etc/localtime", pem[0], pem[1], pem[2], pem[3]]
};

/// The dirs of this process.
pub fn dirs(profile: Option<&Path>) -> Dirs {
    let env = |k| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let links = LINKS.iter().filter_map(|f| std::fs::canonicalize(f).ok()).collect();
    Dirs { home: env("HOME"), runtime: env("XDG_RUNTIME_DIR"), data: bare_os::data_dir(), cache: bare_os::cache_dir(), profile: profile.map(Path::to_path_buf), download: env("XDG_DOWNLOAD_DIR"), links }
}

/// Make the data, cache and profile folders. Landlock cannot add a rule for a missing folder, and after the sandbox is on,
/// the process cannot make them.
pub fn make_dirs(d: &Dirs) {
    for p in [&d.data, &d.cache, &d.profile].into_iter().flatten() {
        let _ = std::fs::create_dir_all(p);
    }
}

/// Enter the sandbox. `Ok` gives a note for standard error. A thread that runs already is not limited by Landlock, so a
/// second thread is named in the note.
pub fn enter(profile: Option<&Path>) -> Result<String, String> {
    if std::env::var_os("BARE_NO_SANDBOX").is_some_and(|v| v == "1") {
        return Ok("sandbox off (BARE_NO_SANDBOX=1)".into());
    }
    let threads = std::fs::read_dir("/proc/self/task").map_or(0, |d| d.count());
    let d = dirs(profile);
    make_dirs(&d);
    let (read, write) = paths(&d);
    let r: Vec<&Path> = read.iter().map(PathBuf::as_path).collect();
    let w: Vec<&Path> = write.iter().map(PathBuf::as_path).collect();
    let abi = bare_os::sandbox::landlock(&r, &w).map_err(|e| format!("sandbox: Landlock: {e}"))?;
    bare_os::sandbox::seccomp(true).map_err(|e| format!("sandbox: seccomp: {e}"))?;
    Ok(if threads > 1 { format!("sandbox on (Landlock ABI {abi}), but {threads} threads ran before it") } else { String::new() })
}
