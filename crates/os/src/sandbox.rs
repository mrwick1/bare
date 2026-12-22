//! The process sandbox on Linux (`docs/internal/design-safety.md`, part 3, option A).
//!
//! [`landlock`] limits the file system of the calling thread and of the threads it starts later:
//! read paths, and read and write paths. Every other path fails with `PermissionDenied`.
//! Call it before the first thread starts, so that the whole process is limited.
//! It uses the raw system calls of the C library that `std` links. No crate is added.

use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

unsafe extern "C" {
    fn syscall(num: i64, ...) -> i64;
    fn prctl(option: i32, ...) -> i32;
}

// The same numbers on x86_64 and aarch64 (the generic table).
const SYS_CREATE_RULESET: i64 = 444;
const SYS_ADD_RULE: i64 = 445;
const SYS_RESTRICT_SELF: i64 = 446;
const CREATE_RULESET_VERSION: u32 = 1;
const RULE_PATH_BENEATH: i64 = 1;
const PR_SET_NO_NEW_PRIVS: i32 = 38;
const O_PATH: i32 = 0o10000000;

const EXECUTE: u64 = 1 << 0;
const WRITE_FILE: u64 = 1 << 1;
const READ_FILE: u64 = 1 << 2;
const READ_DIR: u64 = 1 << 3;
/// REMOVE_DIR to MAKE_SYM: the rights of ABI 1 that change a directory.
const CHANGE_DIR: u64 = 0b1_1111_1111 << 4;
const REFER: u64 = 1 << 13;
const TRUNCATE: u64 = 1 << 14;
const FILE_RIGHTS: u64 = EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE;

#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
}

#[repr(C, packed)]
struct PathBeneath {
    allowed_access: u64,
    parent_fd: i32,
}

/// The Landlock ABI version of the kernel, or the error when Landlock is off.
pub fn abi() -> io::Result<u32> {
    // SAFETY: a null attribute with size 0 and the VERSION flag only asks for the version.
    let v = unsafe { syscall(SYS_CREATE_RULESET, std::ptr::null::<RulesetAttr>(), 0usize, CREATE_RULESET_VERSION) };
    if v < 0 { Err(io::Error::last_os_error()) } else { Ok(v as u32) }
}

/// Limit the calling thread (and its later threads) to `read` paths and `write` paths (read and write).
/// Execution is denied everywhere. A path that does not exist is skipped. Gives the ABI version used.
pub fn landlock(read: &[&Path], write: &[&Path]) -> io::Result<u32> {
    let abi = abi()?;
    let mut handled = EXECUTE | WRITE_FILE | READ_FILE | READ_DIR | CHANGE_DIR;
    if abi >= 2 {
        handled |= REFER;
    }
    if abi >= 3 {
        handled |= TRUNCATE;
    }
    let attr = RulesetAttr { handled_access_fs: handled };
    // SAFETY: `attr` is a valid ruleset attribute of the given size.
    let fd = unsafe { syscall(SYS_CREATE_RULESET, &attr as *const RulesetAttr, size_of::<RulesetAttr>(), 0u32) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the kernel gave this new descriptor; `File` closes it once.
    let ruleset = unsafe { <File as std::os::fd::FromRawFd>::from_raw_fd(fd as i32) };
    let read_rights = READ_FILE | READ_DIR;
    let rules = read.iter().map(|p| (p, read_rights)).chain(write.iter().map(|p| (p, handled & !EXECUTE)));
    for (path, rights) in rules {
        let Ok(parent) = File::options().read(true).custom_flags(O_PATH).open(path) else { continue };
        let dir = parent.metadata().is_ok_and(|m| m.is_dir());
        let rule = PathBeneath { allowed_access: if dir { rights } else { rights & FILE_RIGHTS }, parent_fd: parent.as_raw_fd() };
        // SAFETY: `rule` is a valid path-beneath attribute and both descriptors are open.
        if unsafe { syscall(SYS_ADD_RULE, ruleset.as_raw_fd(), RULE_PATH_BENEATH, &rule as *const PathBeneath, 0u32) } < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    // SAFETY: plain prctl and Landlock calls on an open ruleset descriptor.
    unsafe {
        if prctl(PR_SET_NO_NEW_PRIVS, 1u64, 0u64, 0u64, 0u64) < 0 || syscall(SYS_RESTRICT_SELF, ruleset.as_raw_fd(), 0u32) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(abi)
}
