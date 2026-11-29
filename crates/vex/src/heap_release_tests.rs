// Tests of `Heap::release_free_pages` (`design-heap-fragmentation.md`, E2). Miri fills released pages with 0xa5 (`bare_os::pages`).
use super::*;

const SIZE: usize = 64;
const CELLS: usize = (BLOCK - FIRST) / SIZE;

fn tag(p: NonNull<u8>, t: u8) {
    // SAFETY: the heap gave SIZE bytes at `p`.
    unsafe { ptr::write_bytes(p.as_ptr(), t, SIZE) };
}

fn holds(p: NonNull<u8>, t: u8) -> bool {
    // SAFETY: as in `tag`.
    unsafe { std::slice::from_raw_parts(p.as_ptr(), SIZE) }.iter().all(|&b| b == t)
}

/// One full block of SIZE cells, with the first, a middle and the last cell kept by a collection and the free pages released.
fn sparse_block() -> (Heap, Vec<NonNull<u8>>, usize) {
    let mut h = Heap::default();
    let cells: Vec<_> = (0..CELLS).map(|_| h.alloc(SIZE).unwrap()).collect();
    assert_eq!(h.mapped_bytes(), BLOCK, "one block holds every cell");
    let kept = vec![cells[0], cells[CELLS / 2], cells[CELLS - 1]];
    for (i, &p) in kept.iter().enumerate() {
        tag(p, i as u8 + 1);
    }
    h.start_mark();
    for &p in &kept {
        // SAFETY: `p` is a live cell of `h`.
        unsafe { h.mark(p) };
    }
    h.finish_mark();
    let bytes = h.release_free_pages();
    (h, kept, bytes)
}

fn released(p: NonNull<u8>) -> u16 {
    // SAFETY: a small cell lies in a block that starts with its header.
    unsafe { (*p.as_ptr().map_addr(|a| a & !(BLOCK - 1)).cast::<Header>()).released }
}

#[test]
fn only_pages_that_no_live_cell_touches_go_back() {
    let (_h, kept, bytes) = sparse_block();
    let touched = kept.iter().fold(1u16, |t, &p| t | cell_pages(SIZE, (p.as_ptr() as usize % BLOCK - FIRST) / SIZE));
    let want = (BLOCK / PAGE) as u32 - touched.count_ones();
    assert_eq!(bytes, want as usize * PAGE);
    assert_eq!(released(kept[0]), !touched);
    for (i, &p) in kept.iter().enumerate() {
        assert!(holds(p, i as u8 + 1), "kept cell {i} lost its bytes");
    }
}

#[test]
fn the_sweep_links_no_cell_of_a_released_page() {
    let (mut h, kept, _) = sparse_block();
    let mask = released(kept[0]);
    // The kept pages give their free cells first; the released pages wait until those are gone.
    let kept_pages = (BLOCK / PAGE) as u32 - mask.count_ones() - 1;
    let before: usize = (0..CELLS).filter(|&i| cell_pages(SIZE, i) & mask == 0).count() - kept.len();
    assert!(kept_pages > 0 && before > 0);
    for _ in 0..before {
        let p = h.alloc(SIZE).unwrap();
        assert_eq!(cell_pages(SIZE, (p.as_ptr() as usize % BLOCK - FIRST) / SIZE) & mask, 0, "a cell of a released page was linked");
    }
    assert_eq!(released(kept[0]), mask, "no page was taken back yet");
}

#[test]
fn released_pages_are_taken_back_before_a_new_block() {
    let (mut h, kept, _) = sparse_block();
    let mut got: Vec<_> = (0..CELLS - kept.len()).map(|_| h.alloc(SIZE).unwrap()).collect();
    assert_eq!(h.mapped_bytes(), BLOCK, "the free cells of the block were enough");
    assert_eq!(released(kept[0]), 0, "every page is in use again");
    for (i, &p) in got.iter().enumerate() {
        tag(p, (i % 200) as u8 + 10);
    }
    for (i, &p) in kept.iter().enumerate() {
        assert!(holds(p, i as u8 + 1), "kept cell {i} was overwritten");
    }
    for (i, &p) in got.iter().enumerate() {
        assert!(holds(p, (i % 200) as u8 + 10), "cell {i} was overwritten");
    }
    got.extend(kept);
    got.sort();
    got.dedup();
    assert_eq!(got.len(), CELLS, "each cell was given once");
}

#[test]
fn a_dead_cell_walk_skips_released_pages() {
    let (mut h, kept, _) = sparse_block();
    h.start_mark();
    for &p in &kept {
        // SAFETY: `p` is a live cell of `h`.
        unsafe { h.mark(p) };
    }
    let mut dead = 0;
    h.visit_dead(|_| dead += 1);
    assert_eq!(dead, 0, "free cells and cells of released pages hold no object");
    h.finish_mark();
}

#[test]
fn a_pooled_block_with_released_pages_is_usable_for_another_class() {
    let (mut h, _, _) = sparse_block();
    // Nothing is kept: the block goes to the pool at its sweep, which the next `start_mark` runs.
    h.start_mark();
    h.finish_mark();
    h.start_mark();
    h.finish_mark();
    let n = (BLOCK - FIRST) / 256;
    let cells: Vec<_> = (0..n).map(|_| h.alloc(256).unwrap()).collect();
    assert_eq!(h.mapped_bytes(), BLOCK, "the pooled block was used again");
    for (i, &p) in cells.iter().enumerate() {
        // SAFETY: the heap gave 256 bytes at `p`.
        unsafe { ptr::write_bytes(p.as_ptr(), i as u8, 256) };
    }
    for (i, &p) in cells.iter().enumerate() {
        // SAFETY: as above.
        assert!(unsafe { std::slice::from_raw_parts(p.as_ptr(), 256) }.iter().all(|&b| b == i as u8));
    }
}
