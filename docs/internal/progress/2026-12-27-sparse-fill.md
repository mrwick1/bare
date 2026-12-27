# Sparse fill out of order

## Problem
`a = new Array(n); for (i = n-1; i >= 0; i--) a[i] = i` is quadratic. Random order is too. At n = 400,000 the descending fill takes 7,922 M instructions (1.33 s). The ascending fill takes 348 M.

## Cause
`Obj::set_element` makes a sparse record (sorted pairs) when a write is 1,024 or more above the capacity. `sparse_set` inserts with `ptr::copy` over all later pairs. A descending insert moves every pair. The record goes dense only when `last < 4 * count`. Until then each insert costs O(count). Total cost before the switch: about (last/4)^2 / 2 pair moves.

## Design
Chosen: after an insert before the last pair, the switch point is 1 element in 16 (`DENSE_RATIO_MOVED`) and not 1 in 4. A write after the last pair keeps 1 in 4 (`DENSE_RATIO`). No new state.
- Why two values: the first version used 1 in 16 for every write. A dense list of 100,000 with 1,000 writes that are 1,500 apart then went from 295 M to 12,974 M instructions, because each far write made the record sparse and dense again. A test pins this case.
- Time: the quadratic part shrinks by (16/4)^2 = 16. It is still quadratic in `last / 16`.
- Memory: dense takes 8 bytes per index and sparse 16 bytes per pair. At 1 in 16 the dense record is at most 8 times the pairs the script already wrote (before: 2 times). The switch needs `count >= last / 16`, so one write never allocates dense memory for a sparse array: `new Array(1e7); a[9999999] = 1` and `a[1e9] = 1` stay at a few pairs. `to_dense` returns `None` when the heap is full and the record stays sparse, as before.
- Behavior: the form already changed at a ratio. Only the ratio moves. Order, holes, `len`, delete, GC (a dense record is scanned whole) are the same code paths.

Rejected: (a) a dense record with holes at the first write below the declared length. It is linear, but `new Array(1e7); a[9999999] = 1` would take 80 MB where it takes 100 bytes now. A bound on the length (for example 1 M values, 8 MB) still gives one write an 8 MB cost and does not help bigger arrays. (b) A gap buffer or an unsorted tail in the sparse record. It is O(1) per insert, but it needs a new field in the record and a change in `find`, `get_element`, `delete_element`, `set_len`, `to_dense` and `to_sparse`. That is more unsafe code, and it conflicts with the `set_len` and `move_dense` branches. Possible later if 1 in 16 is not enough.

## Measurements
Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base `2b0c4784`, release build with symbols. Instructions (`perf stat instructions:u`) in millions, 3 runs each: spread 0 in every cell. The table is for the first version (1 in 16 for every write). The final version was measured again: descending 100,000 is 115, descending 400,000 is 801, random 100,000 is 481, random 400,000 is 2,088, and the ascending, far and id pages are not slower than the table. Page: `~/.cache/10wh/fix/sparse-fill/`.

| Page | Before | After | Change |
|---|---|---|---|
| small array (100, descending) | 4 | 4 | 0 |
| ascending 10,000 | 13 | 13 | 0 |
| ascending 100,000 | 90 | 90 | 0 |
| ascending 400,000 | 348 | 348 | 0 |
| descending 10,000 | 19 | 13 | 1.5x |
| descending 100,000 | 575 | 118 | 4.9x |
| descending 400,000 | 7,922 | 815 | 9.7x |
| random 10,000 | 59 | 56 | |
| random 100,000 | 751 | 527 | |
| random 400,000 | 5,680 | 2,271 | 2.5x |
| `new Array(1e7)`, one write at the end | 4 | 4 | 0 |
| 1,000 random ids under 10 M | 7 | 7 | 0 |
| 10,000 random ids under 10 M | 62 | 62 | 0 |
| dense 100,000, then 1,000 writes that are 1,500 apart (final version, 1 run) | 295 | 286 | 0 |
| dense 10,000, then 100 such writes (final version, 1 run) | 35 | 35 | 0 |

The random pages include the shuffle in JS. The same page with a dense write (`a[i]=p[i]`) costs 508 M at 100,000 and 2,017 M at 400,000. Without that control the sparse part is 243 M -> 19 M (100,000) and 3,663 M -> 254 M (400,000), about 13x.

Peak RSS (KB), before -> after: small 16652 -> 17060; far 16656 -> 17084; ids 16844 -> 17360; desc 400,000 25488 -> 20820; rand 400,000 29860 -> 29648. The 0.4 MB step on the pages with no sparse fill (small, far, ids) is not from this change on these paths (hypothesis: a different binary layout; not investigated).

## Tests
`crates/vex/src/object_sparse_fill_tests.rs`, the first 4 ran on the old code first (all pass there):
- a seeded random test of set, delete, length and read against a `BTreeMap`, in phases that cross dense -> sparse and sparse -> dense;
- descending, shuffled and ascending fills of a declared length read back, and end dense (this one checks the new policy only in the dense end state, which the old code reaches too);
- one far write keeps a record of at most 16 values (`new Array(1e7)`, `a[1e9]`, `a[u32::MAX-1]`);
- 1,000 random ids under 10 M stay sparse;
- far writes after the end of a dense list do not make it dense again each time (this one fails on the first version).

Results on the new code: `cargo test -p bare-vex --lib object::` 31 passed (with the 5 new, final version, after the merge with main). Miri (`cargo +nightly miri test -p bare-vex --lib -- sparse_fill_tests::<name>`, one process each, arrays under 2,000 elements): the first 4 passed on the first version; the random test takes 185 s. The fifth test passed under Miri on the final version (19 s). The first 4 did not run again under Miri: the final version changes only a ratio, no unsafe code.

## Not tested
Cost-gate rows (`interp_load`, `cost_matrix.sh -g`) did not run: the change is one ratio on the sparse insert path, and the ascending rows are equal to the instruction. Old device (CPU quota) did not run. Frozen arrays, getters and prototype elements are not in this module and are not touched.

## Noticed, not changed
- Random order is still quadratic in `last / 16`. A fill of a 10 M declared array in descending order stays quadratic until 625,000 pairs.
- A write beyond `cap + 1024` of a dense array calls `to_sparse` (O(cap)), and the next line may call `to_dense` again.
