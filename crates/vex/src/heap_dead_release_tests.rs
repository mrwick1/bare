// Tests that `Heap::finish_mark` gives the blocks with no live cell back at once, not at the next collection.
use super::*;

const SIZE: usize = 8192;
const PER_BLOCK: usize = (BLOCK - FIRST) / SIZE;

fn tag(p: NonNull<u8>, size: usize, t: u8) {
    // SAFETY: the heap gave `size` bytes at `p`.
    unsafe { ptr::write_bytes(p.as_ptr(), t, size) };
}

fn holds(p: NonNull<u8>, size: usize, t: u8) -> bool {
    // SAFETY: as in `tag`.
    unsafe { std::slice::from_raw_parts(p.as_ptr(), size) }.iter().all(|&b| b == t)
}

fn mark(h: &mut Heap, keep: &[NonNull<u8>]) {
    h.start_mark();
    for &p in keep {
        // SAFETY: a live cell of `h`.
        unsafe { h.mark(p) };
    }
}

#[test]
fn the_mapped_bytes_fall_at_the_end_of_the_collection() {
    let mut h = Heap::default();
    let blocks = POOL_KEEP + 6;
    let cells: Vec<_> = (0..blocks * PER_BLOCK).map(|_| h.alloc(SIZE).unwrap()).collect();
    assert_eq!(h.mapped_bytes(), blocks * BLOCK);
    tag(cells[0], SIZE, 7);
    mark(&mut h, &cells[..1]);
    h.finish_mark();
    assert_eq!(h.mapped_bytes(), (1 + POOL_KEEP) * BLOCK, "the live block and the pool stay; the rest is back");
    assert!(holds(cells[0], SIZE, 7), "the live cell is untouched");
    // A new allocation takes the pool first, then the OS, and the cells do not overlap.
    let more: Vec<_> = (0..(POOL_KEEP + 2) * PER_BLOCK).map(|_| h.alloc(SIZE).unwrap()).collect();
    for (i, &p) in more.iter().enumerate() {
        tag(p, SIZE, i as u8);
    }
    for (i, &p) in more.iter().enumerate() {
        assert!(holds(p, SIZE, i as u8));
    }
    assert!(holds(cells[0], SIZE, 7));
    assert_eq!(h.mapped_bytes(), (1 + POOL_KEEP + 2) * BLOCK);
}

#[test]
fn a_collection_with_no_live_cell_leaves_the_pool_only() {
    let mut h = Heap::default();
    let cells: Vec<_> = (0..8 * PER_BLOCK).map(|_| h.alloc(SIZE).unwrap()).collect();
    assert_eq!(cells.len(), 8 * PER_BLOCK);
    mark(&mut h, &[]);
    h.finish_mark();
    assert_eq!(h.mapped_bytes(), POOL_KEEP * BLOCK);
    assert_eq!(h.marked_bytes(), 0);
    // Another collection finds nothing more to free, and an allocation still works.
    mark(&mut h, &[]);
    h.finish_mark();
    assert_eq!(h.mapped_bytes(), POOL_KEEP * BLOCK);
    let p = h.alloc(SIZE).unwrap();
    tag(p, SIZE, 9);
    assert!(holds(p, SIZE, 9));
}

#[test]
fn a_block_with_a_live_cell_stays_and_is_swept_later() {
    let mut h = Heap::default();
    let cells: Vec<_> = (0..4 * PER_BLOCK).map(|_| h.alloc(SIZE).unwrap()).collect();
    let keep: Vec<_> = cells.iter().copied().step_by(PER_BLOCK).collect();
    for (i, &p) in keep.iter().enumerate() {
        tag(p, SIZE, i as u8 + 1);
    }
    mark(&mut h, &keep);
    h.finish_mark();
    assert_eq!(h.mapped_bytes(), 4 * BLOCK, "each block holds a live cell");
    // The dead cells of the blocks are free for the next allocations: no new block.
    let again: Vec<_> = (0..4 * (PER_BLOCK - 1)).map(|_| h.alloc(SIZE).unwrap()).collect();
    assert_eq!(h.mapped_bytes(), 4 * BLOCK);
    assert!(again.iter().all(|p| !keep.contains(p)));
    for (i, &p) in keep.iter().enumerate() {
        assert!(holds(p, SIZE, i as u8 + 1));
    }
}

#[test]
fn the_dead_cells_of_the_next_collection_are_counted_once() {
    let mut h = Heap::default();
    // Class A (8192): all dead. Class B (64): half live.
    let a: Vec<_> = (0..3 * PER_BLOCK).map(|_| h.alloc(SIZE).unwrap()).collect();
    let b: Vec<_> = (0..100).map(|_| h.alloc(64).unwrap()).collect();
    assert_eq!(a.len(), 3 * PER_BLOCK);
    let keep: Vec<_> = b.iter().copied().step_by(2).collect();
    mark(&mut h, &keep);
    h.finish_mark();
    // Ten new cells of class A come from the pool; the next collection finds them dead, and only them.
    let fresh: Vec<_> = (0..10).map(|_| h.alloc(SIZE).unwrap()).collect();
    for &p in &fresh {
        // SAFETY: the heap gave a cell of 8192 bytes; a header is the first 8 bytes of a cell in the real use.
        unsafe { p.as_ptr().cast::<u64>().write(0) };
    }
    mark(&mut h, &keep);
    let mut dead = 0;
    h.visit_dead(|_| dead += 1);
    assert_eq!(dead, 10);
    h.finish_mark();
}

#[test]
fn blocks_of_fixed_cells_with_no_live_cell_go_back_too() {
    let mut h = Heap::default();
    let n = (BLOCK - FIRST) / 64;
    let cells: Vec<_> = (0..8 * n).map(|_| h.alloc_fixed(64).unwrap()).collect();
    assert_eq!(cells.len(), 8 * n);
    let keep = h.alloc(64).unwrap();
    assert_eq!(h.mapped_bytes(), 9 * BLOCK);
    mark(&mut h, &[keep]);
    h.finish_mark();
    assert_eq!(h.mapped_bytes(), (1 + POOL_KEEP) * BLOCK, "the ordinary block stays; the fixed blocks are pooled or back");
}

// Miri would take hours on 200,000 objects: the heap tests above cover the same code.
#[test]
#[cfg_attr(miri, ignore)]
fn a_script_heap_frees_its_dead_blocks_in_the_first_collection() {
    use crate::script::load;
    let src = "var calls = 0, live = { a: 1 }, f = new FinalizationRegistry(function () { calls++; }), w = new WeakRef(live), dead = [];\
        (function () {\
            var g = [];\
            for (var i = 0; i < 200000; i++) g.push({ x: i, y: 'q' + i });\
            for (var i = 0; i < 100; i++) { var o = { n: i }; dead.push(new WeakRef(o)); f.register(o, i, { t: i }); }\
        })();\
        function again() { var g = [], s = 0; for (var i = 0; i < 20000; i++) g.push({ x: i, y: 'z' + i }); for (var i = 0; i < g.length; i++) s += g[i].x; return s + w.deref().a; }\
        function chk() { return [w.deref() === live, dead.length].join(); }";
    let mut vm = load(src).unwrap();
    vm.realm.heap.set_trigger(crate::heap::Trigger { min: usize::MAX, slack: 0 });
    vm.run_main(0).unwrap();
    let before = vm.realm.heap.mapped_bytes();
    vm.collect_idle();
    let first = vm.realm.last_gc;
    let after = vm.realm.heap.mapped_bytes();
    assert!(after < before / 2, "{after} against {before}");
    assert_eq!(first.cleared, 200, "{first:?}");
    vm.collect_idle();
    assert_eq!(vm.realm.last_gc.cleared, 0, "{:?}", vm.realm.last_gc);
    assert_eq!(vm.realm.heap.mapped_bytes(), after, "a second collection frees no more blocks");
    assert_eq!(vm.global_text("calls"), "0");
    let f = vm.global("again");
    let g = vm.realm.global.value();
    let r = vm.call(f, g, &[]).unwrap();
    assert_eq!(vm.display(r, false), (20000u64 * 19999 / 2 + 1).to_string());
    vm.collect_idle();
    let chk = vm.global("chk");
    let r = vm.call(chk, g, &[]).unwrap();
    assert_eq!(vm.display(r, false), "true,100");
}
