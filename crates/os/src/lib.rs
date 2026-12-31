//! The OS layer for services other than the window. `docs/internal/decisions.md` ("Cross-platform core") asks for it.
//!
//! The core crates call these functions and never the OS. Each module has one function per service,
//! with one implementation per OS behind `cfg`.

pub mod cold;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod dl;
/// Run-time libraries: see `dl.rs`. Other systems open none yet, so media is not supported there.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub mod dl {
    pub struct Lib;

    impl Lib {
        pub fn open(_: &str) -> Option<Lib> {
            None
        }

        pub fn sym(&self, _: &str) -> Option<*mut std::ffi::c_void> {
            None
        }
    }
}
pub mod dns;
pub mod fonts;
#[cfg(target_os = "macos")]
pub mod framework;
pub mod fs;
pub mod ipc;
pub mod metrics;
pub mod pages;
#[cfg(target_os = "linux")]
pub mod portal;
/// The file dialog: see the Linux `portal.rs`. Other systems have none yet.
#[cfg(not(target_os = "linux"))]
pub mod portal {
    #[derive(Debug, Clone, Default)]
    pub struct Pick {
        pub title: String,
        pub multiple: bool,
        pub filters: Vec<(String, Vec<(u32, String)>)>,
    }

    pub fn open_files(_: &Pick) -> Result<Vec<std::path::PathBuf>, String> {
        Err("no file dialog on this system".into())
    }
}
pub mod random;
pub mod scheme;
#[cfg(target_os = "linux")]
pub mod sandbox;
#[cfg(all(test, target_os = "linux"))]
mod sandbox_tests;
#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod sandbox_seccomp_tests;
pub mod slab;
pub mod spill;
pub mod trust;
pub mod tz;

/// The browser cache root. An empty BARE_CACHE_DIR disables disk caching.
pub fn cache_dir() -> Option<std::path::PathBuf> {
    use std::{env, path::PathBuf};

    if let Some(dir) = env::var_os("BARE_CACHE_DIR") {
        return (!dir.is_empty()).then(|| PathBuf::from(dir));
    }
    let path = |name| env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "windows") {
        path("LOCALAPPDATA").map(|dir| dir.join("bare").join("cache"))
    } else if cfg!(target_os = "macos") {
        path("HOME").map(|dir| dir.join("Library").join("Caches").join("bare"))
    } else if cfg!(target_os = "linux") {
        path("XDG_CACHE_HOME")
            .or_else(|| path("HOME").map(|dir| dir.join(".cache"))).map(|dir| dir.join("bare"))
    } else {
        None
    }
}

/// A debug build, or a binary in a cargo target directory (a test, or a binary that a test starts).
fn dev_build() -> bool {
    cfg!(debug_assertions) || std::env::current_exe().is_ok_and(|exe| exe.ancestors().skip(1).take(2).any(|d| d.join(".cargo-lock").exists()))
}

/// `cache_dir` for the test driver and the MCP server. A dev build with no `BARE_CACHE_DIR` has none, so that a test never fills the
/// cache of the machine (as `data_dir` does for the profiles).
pub fn agent_cache_dir() -> Option<std::path::PathBuf> {
    if std::env::var_os("BARE_CACHE_DIR").is_none() && dev_build() {
        return None;
    }
    cache_dir()
}

/// The root of the data that the browser keeps (the profiles). An empty BARE_DATA_DIR turns it off: no profile is saved.
/// With no BARE_DATA_DIR, a debug build or a binary in a cargo target directory (a test in `target/<profile>/deps`, or a binary that
/// a test starts in `target/<profile>`, where cargo keeps `.cargo-lock`) has no data directory. So a test never opens the profiles
/// of the machine, also in a release build and when it runs outside cargo.
pub fn data_dir() -> Option<std::path::PathBuf> {
    use std::{env, path::PathBuf};

    if let Some(dir) = env::var_os("BARE_DATA_DIR") {
        return (!dir.is_empty()).then(|| PathBuf::from(dir));
    }
    if dev_build() {
        return None;
    }
    let path = |name| env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "windows") {
        path("LOCALAPPDATA").map(|dir| dir.join("bare"))
    } else if cfg!(target_os = "macos") {
        path("HOME").map(|dir| dir.join("Library").join("Application Support").join("bare"))
    } else if cfg!(target_os = "linux") {
        path("XDG_DATA_HOME")
            .or_else(|| path("HOME").map(|dir| dir.join(".local").join("share"))).map(|dir| dir.join("bare"))
    } else {
        None
    }
}
