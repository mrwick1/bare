//! The paths of the window sandbox: the home folder and its hidden folders stay closed.

use crate::sandbox::{Dirs, paths};
use std::path::{Path, PathBuf};

fn covered(list: &[PathBuf], p: &str) -> bool {
    list.iter().any(|d| Path::new(p).starts_with(d))
}

#[test]
fn home_secrets_are_closed_and_user_folders_open() {
    let d = Dirs {
        home: Some("/home/u".into()),
        runtime: Some("/run/user/1000".into()),
        data: Some("/home/u/.local/share/bare".into()),
        cache: Some("/home/u/.cache/bare".into()),
        profile: Some("/home/u/.local/share/bare/profiles/default".into()),
        download: None,
        links: vec!["/run/systemd/resolve/stub-resolv.conf".into()],
    };
    let (read, write) = paths(&d);
    for secret in ["/home/u/.ssh/id_ed25519", "/home/u/.gnupg/x", "/home/u/.config/x", "/home/u/notes.txt", "/root/x"] {
        assert!(!covered(&read, secret) && !covered(&write, secret), "{secret} is open");
    }
    assert!(covered(&write, "/home/u/.local/share/bare/profiles/default/session.bin"));
    assert!(covered(&write, "/home/u/.cache/bare/crl/a.crl"));
    assert!(covered(&write, "/home/u/Downloads/a.zip"));
    assert!(covered(&read, "/home/u/Pictures/a.png") && !covered(&write, "/home/u/Pictures/a.png"));
    assert!(covered(&read, "/etc/ssl/certs/ca-certificates.crt") && covered(&read, "/usr/share/zoneinfo/UTC"));
    assert!(covered(&read, "/run/user/1000/wayland-1"));
    assert!(covered(&read, "/run/systemd/resolve/stub-resolv.conf") && !covered(&read, "/run/other"));
}
