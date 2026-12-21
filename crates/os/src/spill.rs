//! Text in a read-only file mapping, for the script source of the JavaScript engine (`bare-vex`, `source_map.rs`).
//!
//! [`spill`] writes a text to the spill file and maps it read-only. The process has one spill file. It is made in the cache root
//! ([`crate::cache_dir`]), else in the temp dir, and is unlinked at once: it ends with the process, and no text outlives it.
//! [`Mapped::give_back`] gives the pages back to the OS. They are clean file pages, so the next read takes them from the page cache
//! again (a minor fault), and while they are out they cost the process no memory. Windows and Miri have no spill: [`spill`] fails, and
//! the caller keeps the text on the heap.
//!
//! [`pack`] is for small texts. It appends them to chunks of [`MAX_PACKED`] bytes that stay mapped, so thousands of texts cost a few
//! mappings, and [`give_back_packed`] gives all their pages back. A chunk is freed (unmapped, its disk blocks released) when each text
//! in it is dropped; a chunk with a live text keeps the dead texts next to it until then. The open chunk starts again at its first
//! byte when all of its texts are dropped.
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

/// The size of a chunk of [`pack`], and the largest text that it takes.
pub const MAX_PACKED: usize = 1 << 20;

/// A small text of [`pack`]: bytes in a chunk of the spill file that stays mapped. Dropping it lets the chunk go when it was the last
/// text of the chunk.
pub struct Packed {
    ptr: std::ptr::NonNull<u8>,
    len: usize,
    chunk: u64,
}

impl Packed {
    /// The text.
    pub fn as_str(&self) -> &str {
        // SAFETY: the chunk of `ptr..ptr + len` stays mapped while this text is alive (it counts it), and holds the bytes of a `&str`.
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.ptr.as_ptr(), self.len)) }
    }
}

impl Drop for Packed {
    fn drop(&mut self) {
        os::unpack(self.chunk);
    }
}

/// Append `text` (not empty, at most [`MAX_PACKED`] bytes) to the open chunk of the spill file.
pub fn pack(text: &str) -> io::Result<Packed> {
    if text.is_empty() || text.len() > MAX_PACKED {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let (ptr, chunk) = os::pack(text.as_bytes())?;
    Ok(Packed { ptr, len: text.len(), chunk })
}

/// Give the pages of every chunk of [`pack`] back to the OS. The texts stay readable.
pub fn give_back_packed() {
    os::give_back_packed();
}

/// Whether `dir` is on a RAM-backed file system (tmpfs, ramfs). Pages that a spill file gives back free no memory there. Only Linux
/// on a 64-bit target tells; every other target, and Miri, answers `false`.
pub fn ram_backed(dir: &std::path::Path) -> bool {
    #[cfg(all(target_os = "linux", target_pointer_width = "64", not(miri)))]
    {
        use std::os::unix::ffi::OsStrExt;
        const TMPFS_MAGIC: u64 = 0x0102_1994;
        const RAMFS_MAGIC: u64 = 0x8584_58f6;
        unsafe extern "C" {
            fn statfs(path: *const std::ffi::c_char, buf: *mut u64) -> i32;
        }
        let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
        // `struct statfs` is 120 bytes on x86_64 and aarch64, and starts with `f_type` (a long); the buffer is larger.
        let mut buf = [0u64; 32];
        // SAFETY: `path` is a NUL-terminated string and `buf` is larger than `struct statfs`.
        let ok = unsafe { statfs(path.as_ptr(), buf.as_mut_ptr()) } == 0;
        ok && matches!(buf[0], TMPFS_MAGIC | RAMFS_MAGIC)
    }
    #[cfg(not(all(target_os = "linux", target_pointer_width = "64", not(miri))))]
    {
        let _ = dir;
        false
    }
}

/// The directory of the spill and cold files: the cache root, else the temp dir. A directory on a RAM-backed file system loses to one
/// that is not. When both are RAM-backed, the first is used and one warning goes to stderr per process.
pub(crate) fn dir() -> std::path::PathBuf {
    pick(crate::cache_dir().filter(|d| std::fs::create_dir_all(d).is_ok()), std::env::temp_dir())
}

fn pick(cache: Option<std::path::PathBuf>, temp: std::path::PathBuf) -> std::path::PathBuf {
    static WARNED: std::sync::Once = std::sync::Once::new();
    let first = cache.clone().unwrap_or_else(|| temp.clone());
    match cache.into_iter().chain([temp]).find(|d| !ram_backed(d)) {
        Some(dir) => dir,
        None => {
            WARNED.call_once(|| eprintln!("bare: the spill files are in {}, which is RAM-backed; giving pages back frees no memory", first.display()));
            first
        }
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
    use std::collections::BTreeMap;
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

    /// A chunk of [`super::pack`]: its mapping, the bytes in use and the texts that are alive.
    struct Chunk {
        ptr: Ptr,
        fill: usize,
        live: usize,
    }

    struct Ptr(NonNull<u8>);
    // SAFETY: the address of a read-only mapping; the chunk is changed only under the lock of `FILE`.
    unsafe impl Send for Ptr {}

    /// The spill file, the end of its last text or chunk, the chunks by their offset in the file, and the offset of the open one.
    struct State {
        file: File,
        end: u64,
        chunks: BTreeMap<u64, Chunk>,
        open: Option<u64>,
    }

    static FILE: Mutex<Option<State>> = Mutex::new(None);

    /// The state, made at the first use.
    fn state(guard: &mut Option<State>) -> io::Result<&mut State> {
        if guard.is_none() {
            *guard = Some(State { file: open()?, end: 0, chunks: BTreeMap::new(), open: None });
        }
        Ok(guard.as_mut().expect("the spill file is open"))
    }

    /// Free the disk blocks of `len` bytes at `off`; the file keeps its size, so no other offset moves.
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    fn punch(file: &File, off: u64, len: usize) {
        #[cfg(target_os = "linux")]
        {
            const PUNCH_HOLE_KEEP_SIZE: i32 = 0x02 | 0x01;
            // SAFETY: a call on an open file descriptor; an error leaves the blocks in the file.
            unsafe { fallocate(file.as_raw_fd(), PUNCH_HOLE_KEEP_SIZE, off as i64, len as i64) };
        }
    }

    impl State {
        /// Unmap the chunk at `key` and free its disk blocks. No text of it is alive.
        fn free_chunk(&mut self, key: u64) {
            if let Some(c) = self.chunks.remove(&key) {
                // SAFETY: the whole mapping of the chunk, and no text reads it (`live` is 0).
                unsafe { munmap(c.ptr.0.as_ptr().cast(), super::MAX_PACKED) };
                punch(&self.file, key, super::MAX_PACKED);
            }
        }
    }

    pub fn pack(bytes: &[u8]) -> io::Result<(NonNull<u8>, u64)> {
        let mut guard = FILE.lock().unwrap_or_else(|e| e.into_inner());
        let st = state(&mut guard)?;
        let fits = |st: &State, k: u64| st.chunks[&k].fill + bytes.len() <= super::MAX_PACKED;
        let key = match st.open.filter(|k| fits(st, *k)) {
            Some(k) => k,
            None => {
                let off = st.end.next_multiple_of(ALIGN);
                // SAFETY: a new read-only mapping; no existing memory is touched. The pages that no text wrote are never read.
                let p = unsafe { mmap(std::ptr::null_mut(), super::MAX_PACKED, PROT_READ, MAP_SHARED, st.file.as_raw_fd(), off as i64) };
                if p as isize == -1 {
                    return Err(io::Error::last_os_error());
                }
                st.end = off + super::MAX_PACKED as u64;
                st.chunks.insert(off, Chunk { ptr: Ptr(NonNull::new(p.cast()).expect("mmap gave a non-null address")), fill: 0, live: 0 });
                // The full chunk goes when its texts do.
                if let Some(old) = st.open.replace(off)
                    && st.chunks[&old].live == 0
                {
                    st.free_chunk(old);
                }
                off
            }
        };
        let c = st.chunks.get_mut(&key).expect("the open chunk");
        st.file.write_all_at(bytes, key + c.fill as u64)?;
        // SAFETY: `fill + len <= MAX_PACKED`, the size of the mapping.
        let ptr = unsafe { c.ptr.0.add(c.fill) };
        c.fill += bytes.len();
        c.live += 1;
        Ok((ptr, key))
    }

    pub fn unpack(key: u64) {
        let mut guard = FILE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(st) = guard.as_mut() else { return };
        let Some(c) = st.chunks.get_mut(&key) else { return };
        c.live -= 1;
        if c.live > 0 {
            return;
        }
        if st.open == Some(key) {
            // Start the open chunk again: no text reads it.
            c.fill = 0;
        } else {
            st.free_chunk(key);
        }
    }

    /// The chunks that are mapped, for tests.
    #[cfg(test)]
    pub fn chunk_count() -> usize {
        FILE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, |st| st.chunks.len())
    }

    pub fn give_back_packed() {
        let guard = FILE.lock().unwrap_or_else(|e| e.into_inner());
        for c in guard.iter().flat_map(|st| st.chunks.values()) {
            give_back(c.ptr.0, super::MAX_PACKED);
        }
    }

    /// A new file in the cache root (else the temp dir), unlinked at once. `cold.rs` keeps the pages of cold heap blocks in one.
    pub(crate) fn open() -> io::Result<File> {
        let dir = super::dir();
        let mut seed = [0u8; 8];
        crate::random::fill(&mut seed)?;
        let path = dir.join(format!(".bare-spill-{}-{:016x}", std::process::id(), u64::from_ne_bytes(seed)));
        let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path)?;
        std::fs::remove_file(&path)?;
        Ok(file)
    }

    pub fn spill(bytes: &[u8]) -> io::Result<(NonNull<u8>, u64)> {
        let mut guard = FILE.lock().unwrap_or_else(|e| e.into_inner());
        let State { file, end, .. } = state(&mut guard)?;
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

    pub fn drop(p: NonNull<u8>, len: usize, off: u64) {
        // SAFETY: `p..p + len` is the whole mapping of one text, and nothing reads it after this.
        unsafe { munmap(p.as_ptr().cast(), len) };
        if let Some(st) = FILE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            punch(&st.file, off, len);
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

    pub fn pack(_bytes: &[u8]) -> io::Result<(NonNull<u8>, u64)> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn unpack(_chunk: u64) {}

    pub fn give_back_packed() {}
}

#[cfg(all(test, target_os = "linux", not(miri)))]
#[path = "spill_tmpfs_tests.rs"]
mod spill_tmpfs_tests;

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

    use super::os::chunk_count as chunks;

    /// The tests count the chunks of the one spill file of the process: one runs at a time.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn many_small_texts_read_right_and_share_chunks() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let texts: Vec<String> = (0..5000).map(|i| format!("function f{i}() {{ return {i}; }} /* é */")).collect();
        let before = chunks();
        let packed: Vec<Packed> = texts.iter().map(|t| pack(t).unwrap()).collect();
        assert!(chunks() - before <= 2, "5000 texts of about 40 bytes fit in one or two chunks");
        assert!(packed.iter().zip(&texts).all(|(p, t)| p.as_str() == t));
        // A text that is the size of a chunk gets a chunk of its own.
        let big = "x".repeat(MAX_PACKED);
        let b = pack(&big).unwrap();
        assert_eq!(b.as_str().len(), MAX_PACKED);
        assert!(packed.iter().zip(&texts).all(|(p, t)| p.as_str() == t));
    }

    #[test]
    fn packed_texts_read_right_after_the_give_back() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let a = pack("alpha").unwrap();
        let b = pack("beta é ü").unwrap();
        give_back_packed();
        assert_eq!((a.as_str(), b.as_str()), ("alpha", "beta é ü"));
        drop(a);
        give_back_packed();
        assert_eq!(b.as_str(), "beta é ü");
    }

    #[test]
    fn a_full_chunk_goes_when_its_texts_do_and_the_open_one_starts_again() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let text = "y".repeat(MAX_PACKED / 2 + 1);
        let a = pack(&text).unwrap();
        let b = pack(&text).unwrap();
        assert_ne!(a.chunk, b.chunk, "the second text did not fit");
        let n = chunks();
        drop(a);
        assert_eq!(chunks(), n - 1, "the full chunk is unmapped");
        assert_eq!(b.as_str(), text);
        let key = b.chunk;
        drop(b);
        assert_eq!(chunks(), n - 1, "the open chunk stays");
        let c = pack("again").unwrap();
        assert_eq!((c.chunk, c.as_str()), (key, "again"));
    }

    #[test]
    fn a_text_that_cannot_be_packed_is_an_error() {
        assert!(pack("").is_err());
        assert!(pack(&"z".repeat(MAX_PACKED + 1)).is_err());
    }
}
