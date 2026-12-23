//! A single-producer, single-consumer ring of `i16` samples. It carries audio between the PulseAudio thread and the call
//! thread. No call blocks, locks or allocates.

use std::cell::{Cell, UnsafeCell};
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The shared state. Both positions only grow (they wrap with the integer); the index is `position & (capacity - 1)`.
pub struct Ring {
    buf: Box<[UnsafeCell<i16>]>,
    write: AtomicUsize,
    read: AtomicUsize,
}

// SAFETY: the samples in `read..write` belong to the consumer and the others to the producer. A position is stored with
// `Release` after the copy, and the other end loads it with `Acquire` before it touches those samples. There is one
// `Producer` and one `Consumer`, and neither is `Sync`, so each end runs on one thread at a time.
unsafe impl Sync for Ring {}
// SAFETY: the ring owns plain samples.
unsafe impl Send for Ring {}

/// The writing end. It moves between threads, but two threads cannot share it.
pub struct Producer(Arc<Ring>, PhantomData<Cell<()>>);

/// The reading end. It moves between threads, but two threads cannot share it.
pub struct Consumer(Arc<Ring>, PhantomData<Cell<()>>);

impl Ring {
    /// A ring of `capacity` samples. `capacity` is a power of two.
    #[allow(clippy::new_ret_no_self)]
    pub fn new(capacity: usize) -> (Producer, Consumer) {
        assert!(
            capacity.is_power_of_two(),
            "ring capacity {capacity} is not a power of two"
        );
        let ring = Arc::new(Ring {
            buf: (0..capacity).map(|_| UnsafeCell::new(0)).collect(),
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        });
        (
            Producer(ring.clone(), PhantomData),
            Consumer(ring, PhantomData),
        )
    }

    /// The two runs of the buffer that `n` samples from position `pos` cover: the first index, and the length of each run.
    fn runs(&self, pos: usize, n: usize) -> (usize, usize, usize) {
        let at = pos & (self.buf.len() - 1);
        let first = n.min(self.buf.len() - at);
        (at, first, n - first)
    }

    fn data(&self) -> *mut i16 {
        UnsafeCell::raw_get(self.buf.as_ptr())
    }
}

impl Producer {
    /// Write as many samples as fit, and return the count.
    pub fn push(&self, samples: &[i16]) -> usize {
        // SAFETY: the slice is valid for two bytes per sample.
        unsafe { self.push_raw(samples.as_ptr().cast(), samples.len()) }
    }

    /// `push` from a buffer with no alignment rule.
    ///
    /// # Safety
    /// `src` is valid for reads of `2 * samples` bytes.
    pub(crate) unsafe fn push_raw(&self, src: *const u8, samples: usize) -> usize {
        let ring = &*self.0;
        let write = ring.write.load(Ordering::Relaxed);
        let n = samples.min(self.free());
        let (at, first, rest) = ring.runs(write, n);
        // SAFETY: the runs are inside the buffer and hold free samples, which the consumer does not touch. `src` holds `n` samples.
        unsafe {
            std::ptr::copy_nonoverlapping(src, ring.data().add(at).cast::<u8>(), first * 2);
            std::ptr::copy_nonoverlapping(src.add(first * 2), ring.data().cast::<u8>(), rest * 2);
        }
        ring.write.store(write.wrapping_add(n), Ordering::Release);
        n
    }

    /// The number of samples that fit now.
    pub fn free(&self) -> usize {
        self.0.buf.len()
            - self
                .0
                .write
                .load(Ordering::Relaxed)
                .wrapping_sub(self.0.read.load(Ordering::Acquire))
    }

    /// The number of samples that the ring holds.
    pub(crate) fn len(&self) -> usize {
        self.0.buf.len() - self.free()
    }
}

impl Consumer {
    /// Read up to `out.len()` samples, and return the count.
    pub fn pop(&self, out: &mut [i16]) -> usize {
        // SAFETY: the slice is valid for two bytes per sample.
        unsafe { self.pop_raw(out.as_mut_ptr().cast(), out.len()) }
    }

    /// `pop` into a buffer with no alignment rule.
    ///
    /// # Safety
    /// `dst` is valid for writes of `2 * samples` bytes.
    pub(crate) unsafe fn pop_raw(&self, dst: *mut u8, samples: usize) -> usize {
        let ring = &*self.0;
        let read = ring.read.load(Ordering::Relaxed);
        let n = samples.min(self.len());
        let (at, first, rest) = ring.runs(read, n);
        // SAFETY: the runs are inside the buffer and hold written samples, which the producer does not touch. `dst` takes `n` samples.
        unsafe {
            std::ptr::copy_nonoverlapping(ring.data().add(at).cast::<u8>(), dst, first * 2);
            std::ptr::copy_nonoverlapping(ring.data().cast::<u8>(), dst.add(first * 2), rest * 2);
        }
        ring.read.store(read.wrapping_add(n), Ordering::Release);
        n
    }

    /// The number of samples that wait.
    pub fn len(&self) -> usize {
        self.0
            .write
            .load(Ordering::Acquire)
            .wrapping_sub(self.0.read.load(Ordering::Relaxed))
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
