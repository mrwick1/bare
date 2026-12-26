//! What the host and the thin client agree on (`docs/internal/design-shared-profiles.md`, section 8): where the socket is, when an agent
//! uses the host, and the first line of each connection.
//!
//! The folder `$XDG_RUNTIME_DIR/bare` has mode 0700. In it, `<hash>.sock` is the socket and `<hash>.lock` is the lock that the host holds
//! for its whole life (it holds its process id as text). `<hash>` is a hash of the data folder, so each data folder has its own host.
use serde_json::{Value, json};
use std::path::PathBuf;

pub(crate) const PROTOCOL: u32 = 1;

pub(crate) struct Paths {
    pub dir: PathBuf,
    pub sock: PathBuf,
    pub lock: PathBuf,
    /// The name of the systemd unit that runs the host.
    pub unit: String,
}

/// FNV-1a over the bytes of the data folder, as 16 hex digits. It is written by hand because the value must never change between versions.
fn hash(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h = (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

pub(crate) fn paths() -> Option<Paths> {
    let run = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty())?;
    let data = bare_os::data_dir().unwrap_or_default();
    let hash = hash(std::os::unix::ffi::OsStrExt::as_bytes(data.as_os_str()));
    let dir = PathBuf::from(run).join("bare");
    Some(Paths { sock: dir.join(format!("{hash}.sock")), lock: dir.join(format!("{hash}.lock")), unit: format!("bare-host-{hash}"), dir })
}

/// Make the folder of the socket, private to this user, and check it. A folder of another user, or one that others can enter, is refused.
pub(crate) fn private_dir(dir: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    }
    let (owner, mode) = bare_os::ipc::owner_and_mode(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if owner != bare_os::ipc::euid() || mode & 0o077 != 0 {
        return Err(format!("{} is not private to this user", dir.display()));
    }
    Ok(())
}

/// Whether this process may use the host (section 8.4): Linux, `BARE_MCP_HOST=1`, a runtime folder, and no setting that the host cannot
/// give to one client. A setting that is not in the list means an own process, with no message: the agent set it on purpose.
pub(crate) fn eligible() -> bool {
    if !cfg!(target_os = "linux") || std::env::var("BARE_MCP_HOST").as_deref() != Ok("1") || paths().is_none() {
        return false;
    }
    // Settings of one client (`hello` carries them) and of the host itself.
    const KNOWN: [&str; 6] = ["BARE_MCP_TOOLS", "BARE_MCP_SNAPSHOT_MODE", "BARE_DATA_DIR", "BARE_MCP_HOST_IDLE_MS", "BARE_MCP_HOST_SYSTEMD_XDG", "BARE_MCP_HOST_MEM_KIB"];
    std::env::vars_os().filter_map(|(k, _)| k.into_string().ok()).all(|k| !k.starts_with("BARE_") || k == "BARE_MCP_HOST" || KNOWN.contains(&k.as_str()))
}

/// The first line of a connection, from the client.
/// `lost` names the sessions that ended with a host that died. `all_tools`: the agent called `more_tools` before.
pub(crate) fn hello(lost: &[String], all_tools: bool) -> Value {
    json!({
        "protocol": PROTOCOL,
        "version": env!("CARGO_PKG_VERSION"),
        "cwd": std::env::current_dir().ok().map(|d| d.to_string_lossy().into_owned()),
        "wayland": std::env::var("WAYLAND_DISPLAY").ok(),
        "tz": std::env::var("TZ").ok(),
        "tools": (all_tools || std::env::var("BARE_MCP_TOOLS").is_ok_and(|v| v == "all")).then_some("all"),
        "lost": lost,
        "snapshot_mode": std::env::var("BARE_MCP_SNAPSHOT_MODE").ok().filter(|v| v == "all"),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_hash_of_a_folder_never_changes() {
        // Fixed values: the client of one version must find the socket of the host of another.
        assert_eq!(super::hash(b""), "cbf29ce484222325");
        assert_eq!(super::hash(b"a"), "af63dc4c8601ec8c");
    }
}
