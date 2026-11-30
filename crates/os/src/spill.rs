//! Text in a read-only file mapping, for the script source of the JavaScript engine (`bare-vex`, `source_map.rs`).
//!
//! [`spill`] writes a text to the spill file and maps it read-only. The process has one spill file. It is made in the cache root
//! ([`crate::cache_dir`]), else in the temp dir, and is unlinked at once: it ends with the process, and no text outlives it.
//! [`Mapped::give_back`] gives the pages back to the OS. They are clean file pages, so the next read takes them from the page cache
//! again (a minor fault), and while they are out they cost the process no memory. Windows and Miri have no spill: [`spill`] fails, and
//! the caller keeps the text on the heap.
//!
//! The text is valid UTF-8 because [`spill`] wrote it from a `&str`, and nothing else writes the unlinked file. A process of the same
//! user that opens it through `/proc` can change the bytes; such a process can also change the memory of this one.

use std::io;

/// A text of [`spill`]: a read-only mapping of its bytes in the spill file. Dropping it unmaps the bytes and frees them in the file.
pub struct Mapped {
    ptr: std::ptr::NonNull<u8>,
    len: usize,
    off: u64,
}

impl Mapped {
    /// The text.
    pub fn as_str(&self) -> &str {
        // SAFETY: `ptr..ptr + len` is mapped read-only while `self` lives, and holds the bytes of a `&str` (the module comment).
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.ptr.as_ptr(), self.len)) }
    }

    /// Give the pages back to the OS. The text stays readable: the next read maps the pages again from the page cache.
    pub fn give_back(&self) {
        os::give_back(self.ptr, self.len);
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        os::drop(self.ptr, self.len, self.off);
    }
}

#[cfg(all(unix, not(miri)))]
pub(crate) use os::open;

/// Write `text` (not empty) to the spill file and map it read-only.
pub fn spill(text: &str) -> io::Result<Mapped> {
    if text.is_empty() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let (ptr, off) = os::spill(text.as_bytes())?;
    Ok(Mapped { ptr, len: text.len(), off })
}

#[cfg(all(unix, not(miri)))]
mod os {
    use std::ffi::c_void;
    use std::fs::File;
    use std::io;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{FileExt, OpenOptionsExt};
    use std::ptr::NonNull;
    use std::sync::Mutex;

    const PROT_READ: i32 = 1;
    const MAP_SHARED: i32 = 1;
    const MADV_DONTNEED: i32 = 4;
    /// The start of each text in the file: a multiple of every page size (4 KiB, 16 KiB, 64 KiB), as `mmap` needs.
    const ALIGN: u64 = crate::pages::GRANULE as u64;

    unsafe extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
        fn madvise(addr: *mut c_void, len: usize, advice: i32) -> i32;
        #[cfg(target_os = "linux")]
        fn fallocate(fd: i32, mode: i32, off: i64, len: i64) -> i32;
    }

    /// The spill file and the end of its last text.
    static FILE: Mutex<Option<(File, u64)>> = Mutex::new(None);

    /// A new file in the cache root (else the temp dir), unlinked at once. `cold.rs` keeps the pages of cold heap blocks in one.
    pub(crate) fn open() -> io::Result<File> {
        let dir = crate::cache_dir().filter(|d| std::fs::create_dir_all(d).is_ok()).unwrap_or_else(std::env::temp_dir);
        let mut seed = [0u8; 8];
        crate::random::fill(&mut seed)?;
        let path = dir.join(format!(".bare-spill-{}-{:016x}", std::process::id(), u64::from_ne_bytes(seed)));
        let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path)?;
        std::fs::remove_file(&path)?;
        Ok(file)
    }

    pub fn spill(bytes: &[u8]) -> io::Result<(NonNull<u8>, u64)> {
        let mut guard = FILE.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Some((open()?, 0));
        }
        let (file, end) = guard.as_mut().expect("the spill file is open");
        let off = end.next_multiple_of(ALIGN);
        file.write_all_at(bytes, off)?;
        // SAFETY: a new read-only mapping of bytes that the file holds; no existing memory is touched.
        let p = unsafe { mmap(std::ptr::null_mut(), bytes.len(), PROT_READ, MAP_SHARED, file.as_raw_fd(), off as i64) };
        if p as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        *end = off + bytes.len() as u64;
        Ok((NonNull::new(p.cast()).expect("mmap gave a non-null address"), off))
    }

    pub fn give_back(p: NonNull<u8>, len: usize) {
        // SAFETY: `p..p + len` is a read-only shared file mapping that the caller owns. The advice drops its page table entries, and the
        // next read maps the same bytes from the file.
        unsafe { madvise(p.as_ptr().cast(), len, MADV_DONTNEED) };
    }

    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    pub fn drop(p: NonNull<u8>, len: usize, off: u64) {
        // SAFETY: `p..p + len` is the whole mapping of one text, and nothing reads it after this.
        unsafe { munmap(p.as_ptr().cast(), len) };
        // Free the disk blocks of the text; the file keeps its size, so no other offset moves.
        #[cfg(target_os = "linux")]
        if let Some((file, _)) = FILE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            const PUNCH_HOLE_KEEP_SIZE: i32 = 0x02 | 0x01;
            // SAFETY: a call on an open file descriptor; an error leaves the blocks in the file.
            unsafe { fallocate(file.as_raw_fd(), PUNCH_HOLE_KEEP_SIZE, off as i64, len as i64) };
        }
    }
}

#[cfg(not(all(unix, not(miri))))]
mod os {
    use std::io;
    use std::ptr::NonNull;

    pub fn spill(_bytes: &[u8]) -> io::Result<(NonNull<u8>, u64)> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn give_back(_p: NonNull<u8>, _len: usize) {}

    pub fn drop(_p: NonNull<u8>, _len: usize, _off: u64) {}
}

#[cfg(all(test, unix, not(miri)))]
mod tests {
    use super::*;

    #[test]
    fn a_spilled_text_reads_right_after_the_give_back() {
        let text: String = (0..20_000).map(|i| format!("line {i}\n")).collect();
        let a = spill(&text).unwrap();
        let b = spill("é and ü").unwrap();
        assert_eq!(a.as_str(), text);
        a.give_back();
        b.give_back();
        assert_eq!(a.as_str(), text);
        assert_eq!(b.as_str(), "é and ü");
        drop(a);
        assert_eq!(b.as_str(), "é and ü");
        assert!(spill("").is_err());
    }
}
