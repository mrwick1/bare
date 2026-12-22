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

/// System calls that a browser does not need, denied with `EPERM` (x86_64 numbers): starting a program, tracing another
/// process, mounts and namespaces, eBPF, kernel modules and `kexec`, reading the memory of another process, `perf`,
/// `userfaultfd`, the kernel key store and `io_uring` (its operations skip this filter).
#[cfg(target_arch = "x86_64")]
const DENY: &[u32] = &[59, 322, 101, 165, 166, 155, 161, 321, 175, 313, 176, 246, 320, 272, 308, 310, 311, 298, 323, 250, 248, 249, 425, 426, 427];

/// Deny the calls of [`DENY`]. `all_threads`: on every thread of the process (`SECCOMP_FILTER_FLAG_TSYNC`), else on the calling
/// thread and its later threads. Only on x86_64; other systems get `Unsupported`.
#[cfg(target_arch = "x86_64")]
pub fn seccomp(all_threads: bool) -> io::Result<()> {
    #[repr(C)]
    struct Insn {
        code: u16,
        jt: u8,
        jf: u8,
        k: u32,
    }
    #[repr(C)]
    struct Prog {
        len: u16,
        filter: *const Insn,
    }
    const LD_W_ABS: u16 = 0x20;
    const JEQ_K: u16 = 0x15;
    const JGE_K: u16 = 0x35;
    const RET_K: u16 = 0x06;
    const AUDIT_ARCH_X86_64: u32 = 0xc000_003e;
    const X32_BIT: u32 = 0x4000_0000;
    const RET_ALLOW: u32 = 0x7fff_0000;
    const RET_EPERM: u32 = 0x0005_0000 | 1;
    let insn = |code, jt, jf, k| Insn { code, jt, jf, k };
    let n = DENY.len() as u8;
    // seccomp_data: nr at offset 0, arch at offset 4. A call from another ABI (x32 or i386) is denied whole.
    let mut f = vec![insn(LD_W_ABS, 0, 0, 4), insn(JEQ_K, 1, 0, AUDIT_ARCH_X86_64), insn(RET_K, 0, 0, RET_EPERM), insn(LD_W_ABS, 0, 0, 0), insn(JGE_K, n + 1, 0, X32_BIT)];
    for (i, nr) in DENY.iter().enumerate() {
        f.push(insn(JEQ_K, n - i as u8, 0, *nr));
    }
    f.push(insn(RET_K, 0, 0, RET_ALLOW));
    f.push(insn(RET_K, 0, 0, RET_EPERM));
    let prog = Prog { len: f.len() as u16, filter: f.as_ptr() };
    const SYS_SECCOMP: i64 = 317;
    const SET_MODE_FILTER: u32 = 1;
    let flags: u32 = if all_threads { 1 } else { 0 };
    // SAFETY: `prog` points to `f`, which lives to the end of this function; the kernel copies it.
    let r = unsafe {
        if prctl(PR_SET_NO_NEW_PRIVS, 1u64, 0u64, 0u64, 0u64) < 0 {
            return Err(io::Error::last_os_error());
        }
        syscall(SYS_SECCOMP, SET_MODE_FILTER, flags, &prog as *const Prog)
    };
    if r == 0 { Ok(()) } else if r > 0 { Err(io::Error::other(format!("thread {r} could not take the filter"))) } else { Err(io::Error::last_os_error()) }
}

#[cfg(not(target_arch = "x86_64"))]
pub fn seccomp(_all_threads: bool) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}
