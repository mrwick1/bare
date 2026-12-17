//! Cold blocks of the JavaScript heap (`bare-vex`, `heap.rs`; design `docs/internal/design-read-set-memory.md` 4.3). The pages of a
//! block leave RAM and come back at the same address on the next touch, so a raw pointer into the block stays valid.
//!
//! - [`arm`] takes all access away from some pages of a block and makes page 0 read-only. The bytes stay in RAM. Page 0 holds the
//!   header of the block and its first cells: it stays in RAM and readable, and a write to it faults like a touch of another page.
//! - [`evict`] writes the pages of an armed block to a spill file and gives their memory back to the OS.
//! - A touch of such a page faults. The handler finds the block in a fixed table, reads the pages back if they are out, makes them
//!   read-write and marks the block hot. It takes no lock and allocates nothing. The owner of the block reads [`state`] later and
//!   calls [`forget`].
//! - [`watch`] is a window of observation (no eviction): it takes all access away from some pages, and the first touch of a page
//!   gives that page back and records it. [`unwatch`] ends it and says which pages nobody touched. A block of the table is either
//!   armed (or cold, or hot) or watched, never both.
//! - A fault outside an armed or cold page goes to the handler that was installed before (for example the stack overflow guard of
//!   Rust).
//!
//! Unix: `SIGSEGV` and `SIGBUS` with `SA_SIGINFO`, on Linux (x86_64, aarch64) and macOS. Windows: a vectored exception handler; it is
//! not tested. On other targets and under Miri, [`install`] fails and the caller keeps every block in RAM.
//!
//! The table has [`SLOTS`] entries. An entry is the base address of a block and one word: the state, the mask of its pages and its
//! place in the file. The thread that owns a block writes its entry. The handler reads entries with atomic loads only. A key is never
//! made empty again (a removed key becomes a tombstone), so a probe that meets an empty slot ends correctly.
// Miri and targets with no handler build the table, but no fault reaches it.
#![cfg_attr(any(miri, not(any(windows, target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))), allow(dead_code))]

use crate::pages::{GRANULE, PAGE};
use std::io;
use std::ptr::NonNull;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicU64, AtomicUsize, Ordering};

/// The size and alignment of a block.
pub const BLOCK: usize = GRANULE;
/// Entries of the table (16 bytes each, 256 KiB of zero pages until used).
const SLOTS: usize = 1 << 14;
/// The most entries in use: [`arm`] fails above it.
const LIMIT: usize = SLOTS / 4 * 3;
const EMPTY: usize = 0;
const TOMB: usize = 1;
const ARMED: u64 = 1;
const COLD: u64 = 2;
const HOT: u64 = 3;
const STATE: u64 = 3;
/// The entry owns a place in the file.
const FILED: u64 = 4;
/// The entry is a [`watch`]: its mask holds the pages that nobody touched yet.
const WATCH: u64 = 8;
const _: () = assert!(BLOCK / PAGE <= 16, "a u16 holds a bit for each page of a block");

struct Slot {
    base: AtomicUsize,
    meta: AtomicU64,
}

static TABLE: [Slot; SLOTS] = [const { Slot { base: AtomicUsize::new(EMPTY), meta: AtomicU64::new(0) } }; SLOTS];
static USED: AtomicUsize = AtomicUsize::new(0);
static TOUCHES: AtomicU64 = AtomicU64::new(0);
static RESTORES: AtomicU64 = AtomicU64::new(0);
static WATCH_FAULTS: AtomicU64 = AtomicU64::new(0);
/// Nanoseconds that the handler spent reading cold blocks back from the file.
static RESTORE_NS: AtomicU64 = AtomicU64::new(0);
/// The spill file (a file descriptor, or a handle on Windows), or -1.
static FILE: AtomicIsize = AtomicIsize::new(-1);
/// The next unused place in the file and the freed places, in units of [`BLOCK`].
static PLACES: Mutex<(u64, Vec<u64>)> = Mutex::new((0, Vec::new()));

/// The state of a block in the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Protected and in RAM.
    Armed,
    /// Protected, and its bytes are in the file only.
    Cold,
    /// A touch made it read-write again.
    Hot,
}

fn pack(state: u64, mask: u16, place: u64) -> u64 {
    state | (mask as u64) << 8 | place << 24
}

fn mask_of(meta: u64) -> u16 {
    (meta >> 8) as u16
}

fn place_of(meta: u64) -> u64 {
    meta >> 24
}

fn start(base: usize) -> usize {
    (((base / BLOCK) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - SLOTS.trailing_zeros())) as usize
}

fn find(base: usize) -> Option<&'static Slot> {
    let mut i = start(base);
    for _ in 0..SLOTS {
        let s = &TABLE[i];
        match s.base.load(Ordering::Acquire) {
            EMPTY => return None,
            b if b == base => return Some(s),
            _ => i = (i + 1) & (SLOTS - 1),
        }
    }
    None
}

fn insert(base: usize, meta: u64) -> io::Result<()> {
    if USED.load(Ordering::Relaxed) >= LIMIT {
        return Err(io::ErrorKind::OutOfMemory.into());
    }
    let mut i = start(base);
    for _ in 0..SLOTS {
        let s = &TABLE[i];
        let b = s.base.load(Ordering::Acquire);
        if (b == EMPTY || b == TOMB) && s.base.compare_exchange(b, base, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            s.meta.store(meta, Ordering::Release);
            USED.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        }
        i = (i + 1) & (SLOTS - 1);
    }
    Err(io::ErrorKind::OutOfMemory.into())
}

/// Call `f(first page, pages)` for each run of set bits of `mask`.
fn runs(mask: u16, mut f: impl FnMut(usize, usize) -> io::Result<()>) -> io::Result<()> {
    let mut m = mask;
    while m != 0 {
        let k = m.trailing_zeros() as usize;
        let n = (m >> k).trailing_ones() as usize;
        f(k, n)?;
        m &= !((((1u32 << n) - 1) << k) as u16);
    }
    Ok(())
}

fn protect(base: usize, mask: u16, prot: os::Prot) -> io::Result<()> {
    runs(mask, |k, n| os::protect(base + k * PAGE, n * PAGE, prot))
}

/// Install the fault handler, once for the process. False when this target has none.
pub fn install() -> bool {
    static OK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OK.get_or_init(os::install)
}

/// Take all access away from the pages of `mask` (bit `k` is page `k` of [`crate::pages::PAGE`] bytes) of the block at `base`, and
/// make page 0 read-only. A touch of one of those pages, or a write to page 0, makes the whole block read-write again
/// ([`State::Hot`]).
///
/// # Safety
/// `base` is a block of [`crate::pages::map`] aligned to [`BLOCK`], not in the table. Bit 0 of `mask` is clear, and its pages are
/// committed. No system call gets a pointer into the pages while they are protected: it would fail with `EFAULT`. The caller does not
/// write to page 0 until the block is hot.
pub unsafe fn arm(base: NonNull<u8>, mask: u16) -> io::Result<()> {
    if !install() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let b = base.as_ptr() as usize;
    debug_assert!(b.is_multiple_of(BLOCK) && mask & 1 == 0 && mask != 0);
    if find(b).is_some() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    insert(b, pack(ARMED, mask, 0))?;
    if let Err(e) = protect(b, mask, os::NONE).and_then(|()| protect(b, 1, os::READ)) {
        let _ = protect(b, mask | 1, os::RW);
        forget(base);
        return Err(e);
    }
    Ok(())
}

/// Write the pages of an armed block to the spill file and give their memory back. The block is [`State::Cold`] after it.
///
/// # Safety
/// As for [`arm`]; the block is [`State::Armed`].
pub unsafe fn evict(base: NonNull<u8>) -> io::Result<()> {
    let b = base.as_ptr() as usize;
    let s = find(b).ok_or(io::ErrorKind::NotFound)?;
    let meta = s.meta.load(Ordering::Acquire);
    if meta & STATE != ARMED || meta & WATCH != 0 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let fd = file()?;
    let mask = mask_of(meta);
    let place = if meta & FILED != 0 { place_of(meta) } else { take_place() };
    let off = place * BLOCK as u64;
    let wrote = protect(b, mask, os::READ).and_then(|()| runs(mask, |k, n| os::write_at(fd, b + k * PAGE, n * PAGE, off + (k * PAGE) as u64)));
    let closed = protect(b, mask, os::NONE);
    if let Err(e) = wrote.and(closed) {
        let _ = protect(b, mask, os::NONE);
        if meta & FILED == 0 {
            give_place(place);
        }
        return Err(e);
    }
    // The state is cold before the memory goes: a touch from now on reads the file.
    s.meta.store(pack(COLD | FILED, mask, place), Ordering::Release);
    let _ = runs(mask, |k, n| {
        // SAFETY: the pages are inside the block of the caller, and nothing uses them until the handler takes them back.
        unsafe { crate::pages::release(NonNull::new_unchecked((b + k * PAGE) as *mut u8), n * PAGE) }
    });
    Ok(())
}

/// The state of the block at `base`, or `None` when it is not in the table.
pub fn state(base: NonNull<u8>) -> Option<State> {
    let meta = find(base.as_ptr() as usize)?.meta.load(Ordering::Acquire);
    if meta & WATCH != 0 {
        return None;
    }
    Some(match meta & STATE {
        ARMED => State::Armed,
        COLD => State::Cold,
        _ => State::Hot,
    })
}

/// Remove the block at `base` from the table and free its place in the file. The protection does not change: the block is
/// [`State::Hot`], or the caller unmaps it next.
pub fn forget(base: NonNull<u8>) {
    let Some(s) = find(base.as_ptr() as usize) else { return };
    let meta = s.meta.swap(0, Ordering::AcqRel);
    s.base.store(TOMB, Ordering::Release);
    USED.fetch_sub(1, Ordering::Relaxed);
    if meta & FILED != 0 {
        give_place(place_of(meta));
    }
}

/// True when the block at `base` went to the spill file and a touch has read it back since: the heap counts a fault-back.
pub fn was_spilled(base: NonNull<u8>) -> bool {
    find(base.as_ptr() as usize).is_some_and(|s| s.meta.load(Ordering::Acquire) & FILED != 0)
}

/// Start a window of observation of the block at `base`: take all access away from the pages of `mask`. The first touch of a page
/// gives that page back (read-write) and records it; [`unwatch`] says which pages nobody touched. Nothing leaves RAM. Page 0 and
/// the pages outside `mask` are not watched.
///
/// # Safety
/// `base` is a block of [`crate::pages::map`] aligned to [`BLOCK`], not in the table. Bit 0 of `mask` is clear, and its pages are
/// committed. No system call gets a pointer into the pages while they are watched: it would fail with `EFAULT`. The caller calls
/// [`unwatch`] before it unmaps the block or hands it to [`arm`].
pub unsafe fn watch(base: NonNull<u8>, mask: u16) -> io::Result<()> {
    if !install() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let b = base.as_ptr() as usize;
    debug_assert!(b.is_multiple_of(BLOCK) && mask & 1 == 0 && mask != 0);
    if find(b).is_some() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    insert(b, pack(ARMED | WATCH, mask, 0))?;
    if let Err(e) = protect(b, mask, os::NONE) {
        let _ = protect(b, mask, os::RW);
        forget(base);
        return Err(e);
    }
    Ok(())
}

/// End the window of [`watch`]: give back the pages that are still protected and remove the block from the table. Gives the pages
/// that nobody touched (bit `k` is page `k`), or `None` when the block is not watched.
pub fn unwatch(base: NonNull<u8>) -> Option<u16> {
    let s = find(base.as_ptr() as usize)?;
    let meta = s.meta.load(Ordering::Acquire);
    if meta & WATCH == 0 {
        return None;
    }
    let mask = mask_of(meta);
    let _ = protect(base.as_ptr() as usize, mask, os::RW);
    forget(base);
    Some(mask)
}

/// Faults that the handler fixed for a [`watch`] since the start.
pub fn watch_faults() -> u64 {
    WATCH_FAULTS.load(Ordering::Relaxed)
}

/// Nanoseconds that the handler spent reading cold blocks back from the file since the start.
pub fn restore_nanos() -> u64 {
    RESTORE_NS.load(Ordering::Relaxed)
}

/// Faults that the handler fixed since the start (each made a block hot), and how many of them read a block back from the file.
pub fn counts() -> (u64, u64) {
    (TOUCHES.load(Ordering::Relaxed), RESTORES.load(Ordering::Relaxed))
}

fn file() -> io::Result<isize> {
    let fd = FILE.load(Ordering::Acquire);
    if fd >= 0 {
        return Ok(fd);
    }
    // The lock makes one thread open the file.
    let _places = PLACES.lock().unwrap_or_else(|e| e.into_inner());
    if FILE.load(Ordering::Acquire) < 0 {
        FILE.store(os::open()?, Ordering::Release);
    }
    Ok(FILE.load(Ordering::Acquire))
}

fn take_place() -> u64 {
    let mut p = PLACES.lock().unwrap_or_else(|e| e.into_inner());
    p.1.pop().unwrap_or_else(|| {
        p.0 += 1;
        p.0 - 1
    })
}

fn give_place(place: u64) {
    os::punch(FILE.load(Ordering::Acquire), place * BLOCK as u64, BLOCK as u64);
    PLACES.lock().unwrap_or_else(|e| e.into_inner()).1.push(place);
}

/// The handler's work for a fault at `addr`: true when the page was armed or cold and is read-write now.
fn fix(addr: usize) -> bool {
    let b = addr & !(BLOCK - 1);
    let Some(s) = find(b) else { return false };
    let meta = s.meta.load(Ordering::Acquire);
    let mask = mask_of(meta);
    if meta & WATCH != 0 {
        let k = (addr - b) / PAGE;
        if mask >> k & 1 == 0 {
            return false;
        }
        // The page goes back alone. When the kernel has no room for one more mapping, the whole block goes back: its pages count as
        // touched, which only makes them hot.
        let left = if protect(b + k * PAGE, 1, os::RW).is_ok() {
            mask & !(1 << k)
        } else if protect(b, mask, os::RW).is_ok() {
            0
        } else {
            os::die(b"bare: a watched heap page could not be made writable\n")
        };
        s.meta.store(pack(ARMED | WATCH, left, 0), Ordering::Release);
        WATCH_FAULTS.fetch_add(1, Ordering::Relaxed);
        return true;
    }
    if (mask | 1) >> ((addr - b) / PAGE) & 1 == 0 {
        return false;
    }
    match meta & STATE {
        ARMED => {
            if protect(b, mask | 1, os::RW).is_err() {
                os::die(b"bare: a cold heap block could not be made writable\n");
            }
        }
        COLD => {
            // `clock_gettime` is safe in a signal handler.
            let t0 = std::time::Instant::now();
            let (fd, off) = (FILE.load(Ordering::Acquire), place_of(meta) * BLOCK as u64);
            let back = runs(mask, |k, n| {
                let p = b + k * PAGE;
                // SAFETY: `evict` gave these pages back; they belong to the block of the entry.
                unsafe { crate::pages::reuse(NonNull::new_unchecked(p as *mut u8), n * PAGE) }?;
                os::protect(p, n * PAGE, os::RW)?;
                os::read_at(fd, p, n * PAGE, off + (k * PAGE) as u64)
            });
            if back.and_then(|()| protect(b, 1, os::RW)).is_err() {
                os::die(b"bare: a cold heap block could not be read back\n");
            }
            RESTORES.fetch_add(1, Ordering::Relaxed);
            RESTORE_NS.fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
        _ => return false,
    }
    s.meta.store(meta & !STATE | HOT, Ordering::Release);
    TOUCHES.fetch_add(1, Ordering::Relaxed);
    true
}

#[cfg(all(not(miri), any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))))]
mod os {
    use std::ffi::c_void;
    use std::io;
    use std::sync::OnceLock;

    pub type Prot = i32;
    pub const NONE: Prot = 0;
    pub const READ: Prot = 1;
    pub const RW: Prot = 3;
    pub const SIGSEGV: i32 = 11;
    #[cfg(target_os = "linux")]
    pub const SIGBUS: i32 = 7;
    #[cfg(target_os = "macos")]
    pub const SIGBUS: i32 = 10;
    #[cfg(target_os = "linux")]
    pub const SA_SIGINFO: i32 = 4;
    #[cfg(target_os = "macos")]
    pub const SA_SIGINFO: i32 = 0x40;
    #[cfg(target_os = "linux")]
    pub const SA_ONSTACK: i32 = 0x0800_0000;
    #[cfg(target_os = "macos")]
    pub const SA_ONSTACK: i32 = 1;
    /// The offset of `si_addr` in `siginfo_t`.
    #[cfg(target_os = "linux")]
    pub const ADDR_AT: usize = 16;
    #[cfg(target_os = "macos")]
    pub const ADDR_AT: usize = 24;
    const EINTR: i32 = 4;

    /// `struct sigaction` of glibc and musl.
    #[cfg(target_os = "linux")]
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct SigAction {
        pub handler: usize,
        mask: [u64; 16],
        pub flags: i32,
        restorer: usize,
    }

    #[cfg(target_os = "macos")]
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct SigAction {
        pub handler: usize,
        mask: u32,
        pub flags: i32,
    }

    impl SigAction {
        pub fn new(handler: usize, flags: i32) -> SigAction {
            #[cfg(target_os = "linux")]
            return SigAction { handler, mask: [0; 16], flags, restorer: 0 };
            #[cfg(target_os = "macos")]
            return SigAction { handler, mask: 0, flags };
        }
    }

    unsafe extern "C" {
        pub fn sigaction(sig: i32, new: *const SigAction, old: *mut SigAction) -> i32;
        pub fn mprotect(addr: *mut c_void, len: usize, prot: i32) -> i32;
        fn pread(fd: i32, buf: *mut c_void, n: usize, off: i64) -> isize;
        fn pwrite(fd: i32, buf: *const c_void, n: usize, off: i64) -> isize;
        fn write(fd: i32, buf: *const c_void, n: usize) -> isize;
        fn abort() -> !;
        #[cfg(target_os = "linux")]
        fn __errno_location() -> *mut i32;
        #[cfg(target_os = "macos")]
        fn __error() -> *mut i32;
        #[cfg(target_os = "linux")]
        fn fallocate(fd: i32, mode: i32, off: i64, len: i64) -> i32;
    }

    /// The handlers of `SIGSEGV` and `SIGBUS` before [`install`].
    static OLD: OnceLock<[SigAction; 2]> = OnceLock::new();

    fn errno() -> *mut i32 {
        // SAFETY: the C library gives the address of the errno of this thread.
        #[cfg(target_os = "linux")]
        return unsafe { __errno_location() };
        #[cfg(target_os = "macos")]
        return unsafe { __error() };
    }

    pub fn install() -> bool {
        let mut old = [SigAction::new(0, 0); 2];
        for (i, sig) in [SIGSEGV, SIGBUS].into_iter().enumerate() {
            // SAFETY: a query of the current handler into memory of this frame.
            if unsafe { sigaction(sig, std::ptr::null(), &mut old[i]) } != 0 {
                return false;
            }
        }
        if OLD.set(old).is_err() {
            return false;
        }
        let new = SigAction::new(on_fault as *const () as usize, SA_SIGINFO | SA_ONSTACK);
        // SAFETY: `on_fault` is a handler of the `SA_SIGINFO` form that only makes async-signal-safe calls.
        [SIGSEGV, SIGBUS].into_iter().all(|sig| unsafe { sigaction(sig, &new, std::ptr::null_mut()) } == 0)
    }

    extern "C" fn on_fault(sig: i32, info: *mut c_void, ctx: *mut c_void) {
        // SAFETY: the kernel gives a `siginfo_t` for a handler of the `SA_SIGINFO` form; `si_addr` is the address of the fault.
        let addr = unsafe { info.cast::<u8>().add(ADDR_AT).cast::<usize>().read() };
        // SAFETY: the errno of this thread; the handler gives back the value that the interrupted code saw.
        let e = unsafe { errno().read() };
        let fixed = super::fix(addr);
        // SAFETY: as above.
        unsafe { errno().write(e) };
        if !fixed {
            // SAFETY: the arguments of this call, given on.
            unsafe { chain(sig, info, ctx) };
        }
    }

    /// Give the fault to the handler that was there before. A default (or ignored) action is put back, and the fault repeats under
    /// it when the handler returns.
    unsafe fn chain(sig: i32, info: *mut c_void, ctx: *mut c_void) {
        let old = OLD.get().map(|o| o[(sig != SIGSEGV) as usize]);
        match old {
            Some(o) if o.handler > 1 && o.flags & SA_SIGINFO != 0 => {
                // SAFETY: the old handler was installed in the `SA_SIGINFO` form.
                let f: extern "C" fn(i32, *mut c_void, *mut c_void) = unsafe { std::mem::transmute(o.handler) };
                f(sig, info, ctx);
            }
            Some(o) if o.handler > 1 => {
                // SAFETY: the old handler was installed in the plain form.
                let f: extern "C" fn(i32) = unsafe { std::mem::transmute(o.handler) };
                f(sig);
            }
            _ => {
                // SAFETY: the default action; async-signal-safe.
                unsafe { sigaction(sig, &SigAction::new(0, 0), std::ptr::null_mut()) };
            }
        }
    }

    pub fn protect(addr: usize, len: usize, prot: Prot) -> io::Result<()> {
        // SAFETY: the caller owns the pages; the call changes no address.
        if unsafe { mprotect(addr as *mut c_void, len, prot) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub fn read_at(fd: isize, mut addr: usize, mut len: usize, mut off: u64) -> io::Result<()> {
        while len > 0 {
            // SAFETY: `addr..addr + len` is read-write memory of the caller.
            let n = unsafe { pread(fd as i32, addr as *mut c_void, len, off as i64) };
            if n <= 0 {
                let e = io::Error::last_os_error();
                if n < 0 && e.raw_os_error() == Some(EINTR) {
                    continue;
                }
                return Err(if n == 0 { io::ErrorKind::UnexpectedEof.into() } else { e });
            }
            (addr, len, off) = (addr + n as usize, len - n as usize, off + n as u64);
        }
        Ok(())
    }

    pub fn write_at(fd: isize, mut addr: usize, mut len: usize, mut off: u64) -> io::Result<()> {
        while len > 0 {
            // SAFETY: `addr..addr + len` is readable memory of the caller.
            let n = unsafe { pwrite(fd as i32, addr as *const c_void, len, off as i64) };
            if n <= 0 {
                let e = io::Error::last_os_error();
                if n < 0 && e.raw_os_error() == Some(EINTR) {
                    continue;
                }
                return Err(if n == 0 { io::ErrorKind::WriteZero.into() } else { e });
            }
            (addr, len, off) = (addr + n as usize, len - n as usize, off + n as u64);
        }
        Ok(())
    }

    pub fn die(msg: &[u8]) -> ! {
        // SAFETY: async-signal-safe calls; the message is a static string.
        unsafe {
            write(2, msg.as_ptr().cast(), msg.len());
            abort()
        }
    }

    pub fn open() -> io::Result<isize> {
        use std::os::fd::IntoRawFd;
        Ok(crate::spill::open()?.into_raw_fd() as isize)
    }

    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    pub fn punch(fd: isize, off: u64, len: u64) {
        #[cfg(target_os = "linux")]
        if fd >= 0 {
            const PUNCH_HOLE_KEEP_SIZE: i32 = 0x02 | 0x01;
            // SAFETY: a call on the open spill file; an error leaves the blocks in the file.
            unsafe { fallocate(fd as i32, PUNCH_HOLE_KEEP_SIZE, off as i64, len as i64) };
        }
    }
}

#[cfg(all(windows, not(miri)))]
mod os {
    use std::ffi::c_void;
    use std::io;

    pub type Prot = u32;
    pub const NONE: Prot = 0x01; // PAGE_NOACCESS
    pub const READ: Prot = 0x02; // PAGE_READONLY
    pub const RW: Prot = 0x04; // PAGE_READWRITE
    const ACCESS_VIOLATION: u32 = 0xC000_0005;
    const CONTINUE_EXECUTION: i32 = -1;
    const CONTINUE_SEARCH: i32 = 0;

    #[repr(C)]
    struct ExceptionRecord {
        code: u32,
        flags: u32,
        record: *mut ExceptionRecord,
        address: *mut c_void,
        params: u32,
        info: [usize; 15],
    }

    #[repr(C)]
    struct ExceptionPointers {
        record: *mut ExceptionRecord,
        context: *mut c_void,
    }

    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        event: *mut c_void,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AddVectoredExceptionHandler(first: u32, handler: unsafe extern "system" fn(*mut ExceptionPointers) -> i32) -> *mut c_void;
        fn VirtualProtect(addr: *mut c_void, len: usize, prot: u32, old: *mut u32) -> i32;
        fn ReadFile(file: isize, buf: *mut c_void, n: u32, done: *mut u32, at: *mut Overlapped) -> i32;
        fn WriteFile(file: isize, buf: *const c_void, n: u32, done: *mut u32, at: *mut Overlapped) -> i32;
    }

    pub fn install() -> bool {
        // SAFETY: the handler only calls `VirtualProtect`, `VirtualAlloc` and `ReadFile`, and takes no lock.
        !unsafe { AddVectoredExceptionHandler(1, on_fault) }.is_null()
    }

    unsafe extern "system" fn on_fault(p: *mut ExceptionPointers) -> i32 {
        // SAFETY: the system gives a valid exception record.
        let r = unsafe { &*(*p).record };
        if r.code == ACCESS_VIOLATION && r.params >= 2 && super::fix(r.info[1]) { CONTINUE_EXECUTION } else { CONTINUE_SEARCH }
    }

    pub fn protect(addr: usize, len: usize, prot: Prot) -> io::Result<()> {
        let mut old = 0;
        // SAFETY: the caller owns the committed pages; the call changes no address.
        if unsafe { VirtualProtect(addr as *mut c_void, len, prot, &mut old) } != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    fn at(off: u64) -> Overlapped {
        Overlapped { internal: 0, internal_high: 0, offset: off as u32, offset_high: (off >> 32) as u32, event: std::ptr::null_mut() }
    }

    pub fn read_at(file: isize, mut addr: usize, mut len: usize, mut off: u64) -> io::Result<()> {
        while len > 0 {
            let (mut done, mut o) = (0u32, at(off));
            // SAFETY: `addr..addr + len` is read-write memory of the caller; the handle is synchronous.
            if unsafe { ReadFile(file, addr as *mut c_void, len as u32, &mut done, &mut o) } == 0 || done == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            (addr, len, off) = (addr + done as usize, len - done as usize, off + done as u64);
        }
        Ok(())
    }

    pub fn write_at(file: isize, mut addr: usize, mut len: usize, mut off: u64) -> io::Result<()> {
        while len > 0 {
            let (mut done, mut o) = (0u32, at(off));
            // SAFETY: `addr..addr + len` is readable memory of the caller; the handle is synchronous.
            if unsafe { WriteFile(file, addr as *const c_void, len as u32, &mut done, &mut o) } == 0 || done == 0 {
                return Err(io::Error::last_os_error());
            }
            (addr, len, off) = (addr + done as usize, len - done as usize, off + done as u64);
        }
        Ok(())
    }

    pub fn die(_msg: &[u8]) -> ! {
        std::process::abort()
    }

    pub fn open() -> io::Result<isize> {
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::IntoRawHandle;
        const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;
        const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
        let dir = crate::cache_dir().filter(|d| std::fs::create_dir_all(d).is_ok()).unwrap_or_else(std::env::temp_dir);
        let mut seed = [0u8; 8];
        crate::random::fill(&mut seed)?;
        let path = dir.join(format!(".bare-cold-{}-{:016x}", std::process::id(), u64::from_ne_bytes(seed)));
        let f = std::fs::OpenOptions::new().read(true).write(true).create_new(true).attributes(FILE_ATTRIBUTE_TEMPORARY)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE).share_mode(0).open(path)?;
        Ok(f.into_raw_handle() as isize)
    }

    pub fn punch(_file: isize, _off: u64, _len: u64) {}
}

#[cfg(any(miri, not(any(windows, target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))))]
mod os {
    use std::io;

    pub type Prot = i32;
    pub const NONE: Prot = 0;
    pub const READ: Prot = 1;
    pub const RW: Prot = 3;

    pub fn install() -> bool {
        false
    }

    pub fn protect(_addr: usize, _len: usize, _prot: Prot) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn read_at(_fd: isize, _addr: usize, _len: usize, _off: u64) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn write_at(_fd: isize, _addr: usize, _len: usize, _off: u64) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn die(_msg: &[u8]) -> ! {
        std::process::abort()
    }

    pub fn open() -> io::Result<isize> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn punch(_fd: isize, _off: u64, _len: u64) {}
}

#[cfg(all(test, not(miri), any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))))]
#[path = "cold_tests.rs"]
mod tests;
