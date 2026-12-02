//! The scoring path of the find-confidence model allocates nothing: the bins, the score and the verdict.
use bare_drive::findmodel;
use bare_drive::snap::Features;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Counting;
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static A: Counting = Counting;

#[test]
fn bins_score_and_verdict_do_not_allocate() {
    let f = Features { role_overlap: 0.0, name_overlap: 0.33, context_overlap: 1.0, margin: 0.75, tied_best: 1, candidates: 12, coverage: 1.0, exact_name: false, extra_words: 1 };
    let before = ALLOCATIONS.load(Relaxed);
    drop(std::hint::black_box(Box::new(1)));
    assert!(ALLOCATIONS.load(Relaxed) > before, "the counter does not count");
    let before = ALLOCATIONS.load(Relaxed);
    let mut last = ("", 0.0);
    for _ in 0..10_000 {
        last = findmodel::verdict(true, f.tied_best, &f.binned());
    }
    assert_eq!(ALLOCATIONS.load(Relaxed), before, "allocations in the scoring path");
    assert!(last.1.is_finite());
}
