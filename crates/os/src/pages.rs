//! Memory pages straight from the OS, for the heap of the JavaScript engine (`bare-vex`).
//!
//! [`map`] gives `len` bytes of zeroed, read-write memory at an address aligned to [`GRANULE`]. [`unmap`] gives the whole region back
//! to the OS at once. The malloc of the C library keeps freed memory for later, so a heap that must return pages after churn maps its
//! blocks here.
//!
//! Unix maps `len + GRANULE` bytes with `mmap` and unmaps the unaligned ends. Windows reserves and commits with `VirtualAlloc`, whose
//! addresses are already aligned to 64 KiB (the allocation granularity). Under Miri, which runs no system calls, the memory comes from
//! `std::alloc` with the same alignment.

use std::io;
use std::ptr::NonNull;

/// The alignment of every region, and the unit of its length.
pub const GRANULE: usize = 64 * 1024;

/// Give the free pages of the C library heap back to the OS. Only glibc on Linux does anything; `BARE_NO_TRIM=1` turns it off. With
/// another allocator in front of `malloc` the call only trims what glibc still owns.
pub fn trim_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu", not(miri)))]
    {
        static TRIM: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("BARE_NO_TRIM").is_none_or(|v| v != "1"));
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        if *TRIM {
            // SAFETY: glibc; it frees unused pages of the heap and touches no live block.
            unsafe { malloc_trim(0) };
        }
    }
}

/// Map `len` bytes (a multiple of [`GRANULE`], not 0): zeroed, read-write, aligned to [`GRANULE`].
pub fn map(len: usize) -> io::Result<NonNull<u8>> {
    if len == 0 || len % GRANULE != 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "the length is not a positive multiple of GRANULE"));
    }
    let p = os::map(len)?;
    debug_assert_eq!(p.as_ptr() as usize % GRANULE, 0);
    Ok(p)
}

/// The bytes of a file for the life of the process. On Unix the file is mapped: only the pages that are read take memory, and the OS shares
/// them between processes and can drop them. Elsewhere the file is read. The file must not be cut short while the process lives: an
/// installed font is replaced by a new file, not changed in place.
pub fn file(path: &std::path::Path) -> io::Result<&'static [u8]> {
    let f = std::fs::File::open(path)?;
    let len = f.metadata()?.len() as usize;
    if len == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    os::file(f, len)
}

/// The unit of [`release`]. A region of [`map`] is aligned to it.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const PAGE: usize = 16 * 1024;
/// The unit of [`release`]. A region of [`map`] is aligned to it.
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub const PAGE: usize = 4 * 1024;

/// Give the memory of `len` bytes at `p` back to the OS and keep the address range. The bytes must not be read or written until
/// [`reuse`]; after it they are zero or keep their old value. An error leaves the bytes as they were (for example on a system whose
/// page is larger than [`PAGE`]).
///
/// # Safety
/// `p..p + len` is inside one region of [`map`], `p` and `len` are multiples of [`PAGE`], and nothing uses the bytes until [`reuse`].
pub unsafe fn release(p: NonNull<u8>, len: usize) -> io::Result<()> {
    // SAFETY: as above.
    unsafe { os::release(p, len) }
}

/// Make bytes of [`release`] usable again.
///
/// # Safety
/// `p` and `len` are exactly a range that [`release`] gave back.
pub unsafe fn reuse(p: NonNull<u8>, len: usize) -> io::Result<()> {
    // SAFETY: as above.
    unsafe { os::reuse(p, len) }
}

/// Give a region of [`map`] back to the OS.
///
/// # Safety
/// `p` and `len` are exactly a region that [`map`] gave, and nothing uses it after this call.
pub unsafe fn unmap(p: NonNull<u8>, len: usize) -> io::Result<()> {
    // SAFETY: the caller gives a whole region of `map`.
    unsafe { os::unmap(p, len) }
}

#[cfg(miri)]
mod os {
    use super::*;
    use std::alloc::{Layout, alloc_zeroed, dealloc};

    pub fn file(mut f: std::fs::File, len: usize) -> io::Result<&'static [u8]> {
        let mut v = Vec::with_capacity(len);
        io::Read::read_to_end(&mut f, &mut v)?;
        Ok(v.leak())
    }

    pub fn map(len: usize) -> io::Result<NonNull<u8>> {
        let l = Layout::from_size_align(len, GRANULE).map_err(io::Error::other)?;
        // SAFETY: `l` has a non-zero size.
        NonNull::new(unsafe { alloc_zeroed(l) }).ok_or_else(|| io::ErrorKind::OutOfMemory.into())
    }

    pub unsafe fn unmap(p: NonNull<u8>, len: usize) -> io::Result<()> {
        // SAFETY: `p` came from `map` with this layout.
        unsafe { dealloc(p.as_ptr(), Layout::from_size_align_unchecked(len, GRANULE)) };
        Ok(())
    }

    pub unsafe fn release(p: NonNull<u8>, len: usize) -> io::Result<()> {
        // SAFETY: the caller owns the bytes. Writing them catches a read of released memory in a test.
        unsafe { p.as_ptr().write_bytes(0xa5, len) };
        Ok(())
    }

    pub unsafe fn reuse(_p: NonNull<u8>, _len: usize) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(all(unix, not(miri)))]
mod os {
    use super::*;
    use std::ffi::c_void;

    const PROT_READ: i32 = 1;
    const PROT_WRITE: i32 = 2;
    const MAP_PRIVATE: i32 = 2;
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd"))]
    const MAP_ANONYMOUS: i32 = 0x1000;
    #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd")))]
    const MAP_ANONYMOUS: i32 = 0x20;

    unsafe extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
        fn madvise(addr: *mut c_void, len: usize, advice: i32) -> i32;
    }

    /// Linux frees the pages at once; the next touch maps a zero page.
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    const RELEASE: i32 = 4; // MADV_DONTNEED
    /// Darwin takes the pages out of the footprint; `MADV_FREE_REUSE` puts them back in it.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    const RELEASE: i32 = 7; // MADV_FREE_REUSABLE
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    const REUSE: i32 = 8; // MADV_FREE_REUSE

    fn advise(p: NonNull<u8>, len: usize, advice: i32) -> io::Result<()> {
        // SAFETY: the caller owns the mapping, and advice changes no address.
        if unsafe { madvise(p.as_ptr().cast(), len, advice) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub unsafe fn release(p: NonNull<u8>, len: usize) -> io::Result<()> {
        advise(p, len, RELEASE)
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub unsafe fn reuse(p: NonNull<u8>, len: usize) -> io::Result<()> {
        advise(p, len, REUSE)
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub unsafe fn reuse(_p: NonNull<u8>, _len: usize) -> io::Result<()> {
        Ok(())
    }

    fn unmap_raw(a: usize, len: usize) -> io::Result<()> {
        // SAFETY: the caller owns the mapping `a..a + len`.
        if len == 0 || unsafe { munmap(a as *mut c_void, len) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub fn file(f: std::fs::File, len: usize) -> io::Result<&'static [u8]> {
        use std::os::fd::AsRawFd;
        // SAFETY: a new private read-only mapping of `len` bytes at an address that the kernel picks. It is never unmapped.
        let p = unsafe { mmap(std::ptr::null_mut(), len, PROT_READ, MAP_PRIVATE, f.as_raw_fd(), 0) };
        if p as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the mapping has `len` readable bytes for the life of the process, and nothing here writes to it.
        Ok(unsafe { std::slice::from_raw_parts(p.cast(), len) })
    }

    pub fn map(len: usize) -> io::Result<NonNull<u8>> {
        let total = len + GRANULE;
        // SAFETY: a new private anonymous mapping; no existing memory is touched.
        let p = unsafe { mmap(std::ptr::null_mut(), total, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) };
        if p as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        let a = p as usize;
        let start = a.next_multiple_of(GRANULE);
        unmap_raw(a, start - a)?;
        unmap_raw(start + len, a + total - (start + len))?;
        // The aligned part keeps the provenance of the mapping.
        Ok(NonNull::new(p.cast::<u8>().wrapping_add(start - a)).expect("mmap gave a non-null address"))
    }

    pub unsafe fn unmap(p: NonNull<u8>, len: usize) -> io::Result<()> {
        unmap_raw(p.as_ptr() as usize, len)
    }
}

#[cfg(windows)]
mod os {
    use super::*;
    use std::ffi::c_void;

    const MEM_COMMIT: u32 = 0x1000;
    const MEM_RESERVE: u32 = 0x2000;
    const MEM_DECOMMIT: u32 = 0x4000;
    const MEM_RELEASE: u32 = 0x8000;
    const PAGE_READWRITE: u32 = 4;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualAlloc(addr: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
        fn VirtualFree(addr: *mut c_void, size: usize, kind: u32) -> i32;
    }

    pub fn file(mut f: std::fs::File, len: usize) -> io::Result<&'static [u8]> {
        let mut v = Vec::with_capacity(len);
        io::Read::read_to_end(&mut f, &mut v)?;
        Ok(v.leak())
    }

    pub fn map(len: usize) -> io::Result<NonNull<u8>> {
        // SAFETY: a new reservation; no existing memory is touched. The address is a multiple of the 64 KiB allocation granularity.
        let p = unsafe { VirtualAlloc(std::ptr::null_mut(), len, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
        NonNull::new(p.cast::<u8>()).ok_or_else(io::Error::last_os_error)
    }

    pub unsafe fn unmap(p: NonNull<u8>, _len: usize) -> io::Result<()> {
        // SAFETY: `p` is the base of a whole reservation of `map`.
        if unsafe { VirtualFree(p.as_ptr().cast(), 0, MEM_RELEASE) } != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub unsafe fn release(p: NonNull<u8>, len: usize) -> io::Result<()> {
        // SAFETY: the pages are inside a reservation of `map`; the range stays reserved.
        if unsafe { VirtualFree(p.as_ptr().cast(), len, MEM_DECOMMIT) } != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub unsafe fn reuse(p: NonNull<u8>, len: usize) -> io::Result<()> {
        // SAFETY: the pages are reserved by `map` and were decommitted by `release`. The new commit is zeroed.
        let q = unsafe { VirtualAlloc(p.as_ptr().cast(), len, MEM_COMMIT, PAGE_READWRITE) };
        if q.is_null() { Err(io::Error::last_os_error()) } else { Ok(()) }
    }
}

#[cfg(not(any(unix, windows, miri)))]
mod os {
    use super::*;

    pub fn file(mut f: std::fs::File, len: usize) -> io::Result<&'static [u8]> {
        let mut v = Vec::with_capacity(len);
        io::Read::read_to_end(&mut f, &mut v)?;
        Ok(v.leak())
    }

    pub fn map(_len: usize) -> io::Result<NonNull<u8>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub unsafe fn unmap(_p: NonNull<u8>, _len: usize) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub unsafe fn release(_p: NonNull<u8>, _len: usize) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub unsafe fn reuse(_p: NonNull<u8>, _len: usize) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_is_aligned_zeroed_writable_and_given_back() {
        let mut held = Vec::new();
        for n in [1, 2, 5] {
            let len = n * GRANULE;
            let p = map(len).unwrap();
            assert_eq!(p.as_ptr() as usize % GRANULE, 0);
            // SAFETY: `map` gave `len` read-write bytes.
            let s = unsafe { std::slice::from_raw_parts_mut(p.as_ptr(), len) };
            assert!(s.iter().all(|&b| b == 0));
            s[0] = 1;
            s[len - 1] = 2;
            held.push((p, len));
        }
        for (p, len) in held {
            // SAFETY: each region came from `map` and is no longer used.
            unsafe { unmap(p, len) }.unwrap();
        }
        assert!(map(0).is_err() && map(GRANULE + 1).is_err());
    }

    #[test]
    fn a_released_page_can_be_used_again() {
        let p = map(GRANULE).unwrap();
        // SAFETY: `map` gave GRANULE read-write bytes, and each range below is inside it and a multiple of PAGE.
        unsafe {
            p.as_ptr().write_bytes(7, GRANULE);
            let q = NonNull::new_unchecked(p.as_ptr().add(PAGE));
            release(q, 2 * PAGE).unwrap();
            reuse(q, 2 * PAGE).unwrap();
            q.as_ptr().write_bytes(9, 2 * PAGE);
            let s = std::slice::from_raw_parts(p.as_ptr(), GRANULE);
            assert!(s[..PAGE].iter().all(|&b| b == 7) && s[PAGE..3 * PAGE].iter().all(|&b| b == 9) && s[3 * PAGE..].iter().all(|&b| b == 7));
            unmap(p, GRANULE).unwrap();
        }
    }
}
