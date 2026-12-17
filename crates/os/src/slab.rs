//! Write-once arrays in file-backed memory, for the compiler tables of the JavaScript engine (`bare-vex`: root maps, constant data).
//!
//! [`SpillSlab::push_slice`] copies a `&[T]` into a chunk of the slab and gives back a [`SlabSlice`], a read-only view of the copy.
//! A chunk is [`CHUNK`] bytes of an unlinked temp file (the pattern of `spill.rs`: [`crate::spill::open`]) that is mapped read-write and
//! never moves, so a slice stays valid while the slab grows. The slab writes only the bytes that it has not handed out, and no slice
//! changes after the push. A push larger than [`OWN`] gets a chunk of its own, so the tail of the current chunk is not lost.
//!
//! [`SpillSlab::release_pages`] gives the pages of all live chunks back to the OS (`madvise(MADV_DONTNEED)`). A mapping of a file is
//! shared, so the bytes are in the page cache and the file, never lost: the next read maps them again (a minor fault). While they are
//! out they cost the process no memory (RSS). The bytes can stay in the page cache of the system, which is reclaimable. On a file system
//! in RAM (a temp dir on tmpfs) the page cache is the only copy, so the release saves no RAM there.
//!
//! **Ownership.** Each slice holds an `Arc` of its chunk. A chunk is unmapped, and its file blocks are freed, when the slab and every
//! slice of it are gone. So a slice never dangles, whichever drops first, and the caller has no lifetime rule to keep. The slab holds
//! only a `Weak` of each old chunk (for [`SpillSlab::release_pages`]) and a strong reference to the current chunk. A slice costs 24 B,
//! as much as a `Vec`.
//!
//! Windows, Miri and a failed mapping (no temp file, a full disk, no address space) use chunks of the heap instead: the same API,
//! the same slices, and [`SpillSlab::release_pages`] has nothing to release.

use crate::pages::GRANULE;
use std::alloc::{Layout, alloc, dealloc, handle_alloc_error};
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::{Arc, Weak};

/// The size of a normal chunk.
pub const CHUNK: usize = 4 << 20;
/// A push of more bytes than this gets a chunk of its own.
const OWN: usize = CHUNK / 4;
/// The largest alignment that a slice can have: a mapping is aligned to the page, which is 4 KiB or more.
const MAX_ALIGN: usize = 4096;

/// One mapping (or one heap block) that holds the copies of many pushes.
struct Chunk {
    base: NonNull<u8>,
    len: usize,
    src: Src,
}

enum Src {
    Heap,
    #[cfg(all(unix, not(miri)))]
    File { back: Arc<os::Backing>, off: u64 },
}

// SAFETY: a chunk owns its memory. The slab writes only bytes that no slice covers yet, and the slices only read.
unsafe impl Send for Chunk {}
unsafe impl Sync for Chunk {}

impl Chunk {
    fn heap(len: usize) -> Chunk {
        let layout = Layout::from_size_align(len, GRANULE).expect("a chunk layout");
        // SAFETY: `len` is not 0 (a chunk is at least one granule).
        let base = NonNull::new(unsafe { alloc(layout) }).unwrap_or_else(|| handle_alloc_error(layout));
        Chunk { base, len, src: Src::Heap }
    }

    fn give_back(&self) {
        #[cfg(all(unix, not(miri)))]
        if let Src::File { .. } = self.src {
            os::give_back(self.base, self.len);
        }
    }
}

impl Drop for Chunk {
    fn drop(&mut self) {
        match &self.src {
            // SAFETY: the block came from `alloc` with this layout in `Chunk::heap`.
            Src::Heap => unsafe { dealloc(self.base.as_ptr(), Layout::from_size_align_unchecked(self.len, GRANULE)) },
            #[cfg(all(unix, not(miri)))]
            Src::File { back, off } => os::unmap(back, self.base, self.len, *off),
        }
    }
}

/// A read-only view of an array that [`SpillSlab::push_slice`] copied. It derefs to `&[T]`. Cloning it shares the bytes.
pub struct SlabSlice<T> {
    ptr: NonNull<T>,
    len: usize,
    /// The chunk that holds the bytes, which lives as long as this. `None`: no bytes (an empty slice).
    owner: Option<Arc<Chunk>>,
}

// SAFETY: the bytes are never written after the push, so a slice is as shareable as `&[T]`.
unsafe impl<T: Sync> Sync for SlabSlice<T> {}
unsafe impl<T: Sync> Send for SlabSlice<T> {}

impl<T> SlabSlice<T> {
    /// A slice with no element and no chunk.
    pub const fn empty() -> SlabSlice<T> {
        SlabSlice { ptr: NonNull::dangling(), len: 0, owner: None }
    }
}

/// A type for which every bit pattern is a valid value and that has no padding: [`SlabSlice::view`] reads the bytes of one as another.
///
/// # Safety
/// The type is an integer or a float, or an array of them.
pub unsafe trait Plain: Copy {}
macro_rules! plain {
    ($($t:ty)*) => { $(unsafe impl Plain for $t {})* };
}
plain!(u8 u16 u32 u64 i8 i16 i32 i64 f32 f64);

impl<T: Plain> SlabSlice<T> {
    /// `len` values of `U` that start `skip` elements of `T` into the slice: the same bytes, read as another type. A slab stores many
    /// arrays of different types in one slice this way.
    ///
    /// Panics when the range is outside the slice or its address is not aligned for `U`.
    pub fn view<U: Plain>(&self, skip: usize, len: usize) -> &[U] {
        let (from, to) = (skip * size_of::<T>(), skip * size_of::<T>() + len * size_of::<U>());
        assert!(to <= self.len * size_of::<T>(), "the view is outside the slice");
        if len == 0 {
            return &[];
        }
        // SAFETY: the range is inside the bytes of `self` (checked), which `owner` keeps mapped and nothing writes. `U: Plain`, so any
        // bytes are valid `U` (and `T: Plain` made them initialized when they were pushed). The alignment is checked just below.
        let p = unsafe { self.ptr.as_ptr().cast::<u8>().add(from) };
        assert!(p as usize % align_of::<U>() == 0, "the view is not aligned");
        unsafe { std::slice::from_raw_parts(p.cast::<U>(), len) }
    }
}

impl<T> Deref for SlabSlice<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        // SAFETY: `ptr..ptr + len` holds `len` valid `T` (copied by `push_slice`) in memory that `owner` keeps mapped, aligned for `T`,
        // and nothing writes it. An empty slice has a dangling, aligned pointer and no bytes.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl<T> Clone for SlabSlice<T> {
    fn clone(&self) -> Self {
        SlabSlice { ptr: self.ptr, len: self.len, owner: self.owner.clone() }
    }
}

impl<T> Default for SlabSlice<T> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for SlabSlice<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

enum Backend {
    /// No chunk was made yet: the first one opens the file.
    Unopened,
    #[cfg(all(unix, not(miri)))]
    File(Arc<os::Backing>),
    /// No file (Windows, Miri, `in_memory`, or the file did not open).
    Heap,
}

/// A bump allocator over chunks of an unlinked temp file. See the module comment.
pub struct SpillSlab {
    // Read only where the file backend exists.
    #[cfg_attr(not(all(unix, not(miri))), allow(dead_code))]
    backend: Backend,
    /// The chunk that gets the next small push, and the bytes of it that are used.
    cur: Option<(Arc<Chunk>, usize)>,
    /// Every chunk made, for [`SpillSlab::release_pages`]. A dead entry is dropped when the next chunk is made.
    all: Vec<Weak<Chunk>>,
}

impl SpillSlab {
    /// A slab that opens its temp file at the first push.
    pub const fn new() -> SpillSlab {
        SpillSlab { backend: Backend::Unopened, cur: None, all: Vec::new() }
    }

    /// A slab whose chunks are heap blocks: for a target with no mapping, and for tests.
    pub const fn in_memory() -> SpillSlab {
        SpillSlab { backend: Backend::Heap, cur: None, all: Vec::new() }
    }

    /// Copy `data` into the slab and give back a view of the copy. An empty `data` makes no chunk.
    ///
    /// Panics when the alignment of `T` is above 4096.
    pub fn push_slice<T: Copy>(&mut self, data: &[T]) -> SlabSlice<T> {
        assert!(align_of::<T>() <= MAX_ALIGN, "the alignment of the type is above the page");
        let bytes = size_of_val(data);
        if bytes == 0 {
            return SlabSlice::empty();
        }
        let (chunk, at) = self.room(bytes, align_of::<T>());
        // SAFETY: `at..at + bytes` is inside the chunk, aligned for `T`, and no slice covers it yet (`room` took it from the unused tail).
        // The source cannot overlap a chunk that no slice or caller has seen. `T: Copy`, so the bytes are valid `T`.
        let ptr = unsafe {
            let dst = chunk.base.as_ptr().add(at);
            std::ptr::copy_nonoverlapping(data.as_ptr().cast::<u8>(), dst, bytes);
            NonNull::new_unchecked(dst.cast::<T>())
        };
        SlabSlice { ptr, len: data.len(), owner: Some(chunk) }
    }

    /// Give the pages of every live chunk back to the OS. The slices stay readable: a read maps its page again from the file.
    pub fn release_pages(&self) {
        for chunk in self.all.iter().filter_map(Weak::upgrade) {
            chunk.give_back();
        }
    }

    /// A chunk and the offset in it of `bytes` bytes aligned to `align`.
    fn room(&mut self, bytes: usize, align: usize) -> (Arc<Chunk>, usize) {
        if bytes > OWN {
            return (self.chunk(bytes.next_multiple_of(GRANULE)), 0);
        }
        if let Some((chunk, used)) = &mut self.cur {
            let at = used.next_multiple_of(align);
            if at + bytes <= chunk.len {
                *used = at + bytes;
                return (chunk.clone(), at);
            }
        }
        let chunk = self.chunk(CHUNK);
        self.cur = Some((chunk.clone(), bytes));
        (chunk, 0)
    }

    fn chunk(&mut self, len: usize) -> Arc<Chunk> {
        #[cfg(all(unix, not(miri)))]
        {
            if let Backend::Unopened = self.backend {
                self.backend = os::open().map_or(Backend::Heap, |b| Backend::File(Arc::new(b)));
            }
            let back = if let Backend::File(b) = &self.backend { Some(b.clone()) } else { None };
            if let Some(c) = back.and_then(|b| os::map(&b, len).ok()) {
                return self.register(c);
            }
        }
        self.register(Chunk::heap(len))
    }

    fn register(&mut self, chunk: Chunk) -> Arc<Chunk> {
        let chunk = Arc::new(chunk);
        self.all.retain(|w| w.strong_count() > 0);
        self.all.push(Arc::downgrade(&chunk));
        chunk
    }
}

impl Default for SpillSlab {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(all(unix, not(miri)))]
mod os {
    use super::{CHUNK, Chunk, Src};
    use std::ffi::c_void;
    use std::fs::File;
    use std::io;
    use std::os::fd::AsRawFd;
    use std::ptr::NonNull;
    use std::sync::{Arc, Mutex};

    const PROT_READ_WRITE: i32 = 1 | 2;
    const MAP_SHARED: i32 = 1;
    const MADV_DONTNEED: i32 = 4;

    unsafe extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
        fn madvise(addr: *mut c_void, len: usize, advice: i32) -> i32;
        #[cfg(target_os = "linux")]
        fn fallocate(fd: i32, mode: i32, off: i64, len: i64) -> i32;
    }

    /// The file of a slab, and its places.
    pub struct Backing {
        file: File,
        /// The end of the file, and the offsets of freed [`CHUNK`] places.
        pub(super) places: Mutex<(u64, Vec<u64>)>,
    }

    pub fn open() -> io::Result<Backing> {
        Ok(Backing { file: crate::spill::open()?, places: Mutex::new((0, Vec::new())) })
    }

    /// Map a new chunk of `len` bytes (a multiple of the granule) of the file.
    pub fn map(back: &Arc<Backing>, len: usize) -> io::Result<Chunk> {
        let off = {
            let mut p = back.places.lock().unwrap_or_else(|e| e.into_inner());
            match p.1.pop().filter(|_| len == CHUNK) {
                Some(off) => off,
                None => {
                    let off = p.0;
                    back.file.set_len(off + len as u64)?;
                    p.0 += len as u64;
                    off
                }
            }
        };
        let made = reserve(back, off, len).and_then(|()| {
            // SAFETY: a new shared mapping of a range that the file holds; no existing memory is touched.
            let p = unsafe { mmap(std::ptr::null_mut(), len, PROT_READ_WRITE, MAP_SHARED, back.file.as_raw_fd(), off as i64) };
            if p as isize == -1 { Err(io::Error::last_os_error()) } else { Ok(p) }
        });
        match made {
            Ok(p) => Ok(Chunk { base: NonNull::new(p.cast()).expect("mmap gave a non-null address"), len, src: Src::File { back: back.clone(), off } }),
            Err(e) => {
                forget(back, off, len);
                Err(e)
            }
        }
    }

    /// Take the disk blocks of the range now, so a full disk is an error here and not a `SIGBUS` at a write to the mapping. A file
    /// system that cannot reserve is not an error.
    #[cfg(target_os = "linux")]
    fn reserve(back: &Backing, off: u64, len: usize) -> io::Result<()> {
        // SAFETY: a call on an open file descriptor.
        if unsafe { fallocate(back.file.as_raw_fd(), 0, off as i64, len as i64) } == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        // ENOSPC and EDQUOT.
        if matches!(e.raw_os_error(), Some(28 | 122)) { Err(e) } else { Ok(()) }
    }

    #[cfg(not(target_os = "linux"))]
    fn reserve(_: &Backing, _: u64, _: usize) -> io::Result<()> {
        Ok(())
    }

    /// Free the range of the file and, for a normal chunk, its place.
    fn forget(back: &Backing, off: u64, len: usize) {
        #[cfg(target_os = "linux")]
        {
            const PUNCH_HOLE_KEEP_SIZE: i32 = 0x02 | 0x01;
            // SAFETY: a call on an open file descriptor; an error leaves the blocks in the file.
            unsafe { fallocate(back.file.as_raw_fd(), PUNCH_HOLE_KEEP_SIZE, off as i64, len as i64) };
        }
        if len == CHUNK {
            back.places.lock().unwrap_or_else(|e| e.into_inner()).1.push(off);
        }
    }

    pub fn unmap(back: &Backing, p: NonNull<u8>, len: usize, off: u64) {
        // SAFETY: `p..p + len` is the whole mapping of one chunk, and no slice of it is left (the chunk drops last).
        unsafe { munmap(p.as_ptr().cast(), len) };
        forget(back, off, len);
    }

    pub fn give_back(p: NonNull<u8>, len: usize) {
        // SAFETY: `p..p + len` is a shared file mapping. The advice drops its page table entries (a dirty page goes to the page cache
        // first), and the next read maps the same bytes from the file.
        unsafe { madvise(p.as_ptr().cast(), len, MADV_DONTNEED) };
    }
}

#[cfg(test)]
#[path = "slab_tests.rs"]
mod tests;
