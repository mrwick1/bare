# `slice`, `concat`, `indexOf` and `includes` work on the block of values

## Problem
`a.slice()`, `a.concat(b)`, `a.indexOf(x)` and `a.includes(x)` on a dense array cost 130 to 880 instructions for each element
(commit 2b0c4784). React and Redux code copies arrays on each update and tests membership with these calls.

## Cause (confirmed by reading the code and by the counts)
`slice` and `concat` called `has_at`, `get_at` and `put` (then `Realm::define`) for each element. `indexOf` and `includes` called
`has_at`/`get_at` with an f64 index and `strict_eq` for each element. Each step built a key and looked the element up again.

## Design
- `Obj::with_dense` (object.rs) gives the stored values of a dense record as a slice. `Obj::set_dense` replaces the elements of an
  array with a copy of a slice, in one record of exactly that size.
- `slice` and `concat` (bi_array.rs) run the fast path only after the argument conversions and after `species_create`. The result
  must be a real array with plain elements (`plain` and `is_array`). The source must be dense with no hole in the range. Any other
  case takes the old loop, which is unchanged. So a hole (which reads the prototype chain), a Proxy, a sparse array, an
  array-like and a species result that is not plain behave as before. No user code runs between the check and the copy.
- `indexOf` and `includes` scan the dense slice with one loop for each kind of needle: a number (int and double compare by value;
  `includes` also matches NaN), a string, a BigInt, and everything else (bits). A hole stops the scan and the old loop goes on from
  that position, so the prototype chain still decides. A string or BigInt that needs the heap (a rope that must flatten) stops the
  scan too; the caller does `strict_eq` on that one element and restarts the scan after it. Two flat strings are compared without
  the heap after a check of length, form and hash.
- `concat` adds up the sizes first, so its buffer has the exact size and a result over `MAX_DENSE` makes none. When a species gives one of the
  sources as the result, the old loop runs, because it reads what it wrote.
- Complexity: O(n) as before, with 10 to 70 instructions for each element at 100 elements and more (was 130 to 880).
- Rejected: a loop over `get_element` with `strict_eq` for each element. It is shorter, but it keeps a call and an element lookup
  for each element (not measured).

## Measurements
Machine archMachine (Ryzen 9 5900HX), shared with other builds, release build with symbols, base 2b0c4784 against this branch. Page: `array.method()` in a
loop, instructions of the whole `bare --run` minus the same page with an empty loop, divided by calls times elements. 3 runs for each
cell; instruction counts are deterministic, so the spread is 0 to 0.2%. Pages and scripts: `~/.cache/10wh/fix/array-copy/`.

Instructions for each element:

| method, elements | before | after | gain |
|---|---|---|---|
| slice 3 | 1529.7 (1529.7-1529.7) | 1197.3 (1197.3-1197.3) | 1.3x |
| slice 10 | 753.4 (753.4-753.4) | 366.5 (366.5-366.5) | 2.1x |
| slice 100 | 417.2 (417.2-417.2) | 47.0 (47.0-47.0) | 8.9x |
| slice 1000 | 414.0 (414.0-414.0) | 14.2 (14.2-14.2) | 29.1x |
| slice 10000 | 508.7 (508.7-508.7) | 20.2 (20.2-20.2) | 25.2x |
| slice 100000 | 390.1 (390.1-390.1) | 9.8 (9.8-9.8) | 39.7x |
| concat 3 | 1952.1 (1952.1-1952.1) | 1270.5 | 1.5x |
| concat 10 | 1158.6 (1158.6-1158.6) | 398.6 | 2.9x |
| concat 100 | 770.1 (770.1-770.1) | 64.9 | 11.9x |
| concat 1000 | 851.2 (851.2-851.2) | 54.6 | 15.6x |
| concat 10000 | 876.4 (876.4-876.4) | 37.5 | 23.4x |
| concat 100000 | 738.0 (738.0-738.0) | 34.1 | 21.6x |
| includes_miss 3 | 359.3 (359.3-359.3) | 309.0 (309.0-309.0) | 1.2x |
| includes_miss 10 | 198.1 (198.1-198.1) | 104.6 (104.6-104.6) | 1.9x |
| includes_miss 100 | 135.9 (135.9-135.9) | 25.8 (25.8-25.8) | 5.3x |
| includes_miss 1000 | 129.7 (129.7-129.7) | 17.9 (17.9-17.9) | 7.3x |
| includes_miss 10000 | 129.1 (129.1-129.1) | 17.1 (17.1-17.1) | 7.6x |
| includes_miss 100000 | 129.0 (129.0-129.0) | 17.0 (17.0-17.0) | 7.6x |
| includes_str 3 | 647.3 (647.3-647.3) | 471.0 (471.0-471.0) | 1.4x |
| includes_str 10 | 481.8 (481.8-481.8) | 260.9 (260.9-260.9) | 1.8x |
| includes_str 100 | 207.5 (207.5-207.5) | 54.0 (54.0-54.0) | 3.8x |
| includes_str 1000 | 180.1 (180.1-180.1) | 33.3 (33.3-33.3) | 5.4x |
| includes_str 10000 | 177.3 (177.3-177.3) | 31.2 (31.2-31.2) | 5.7x |
| includes_str 100000 | 177.0 (177.0-177.0) | 31.0 (31.0-31.0) | 5.7x |
| indexOf_miss 3 | 439.7 (439.7-439.7) | 290.0 (290.0-290.0) | 1.5x |
| indexOf_miss 10 | 292.2 (292.2-292.2) | 98.9 (98.9-98.9) | 3.0x |
| indexOf_miss 100 | 235.3 (235.3-235.3) | 25.2 (25.2-25.2) | 9.3x |
| indexOf_miss 1000 | 229.6 (229.6-229.6) | 17.8 (17.8-17.8) | 12.9x |
| indexOf_miss 10000 | 229.1 (229.1-229.1) | 17.1 (17.1-17.1) | 13.4x |
| indexOf_miss 100000 | 229.0 (229.0-229.0) | 17.0 (17.0-17.0) | 13.5x |
| indexOf_str 3 | 727.7 (727.7-727.7) | 452.0 (452.0-452.0) | 1.6x |
| indexOf_str 10 | 575.9 (575.9-575.9) | 255.2 (255.2-255.2) | 2.3x |
| indexOf_str 100 | 306.9 (306.9-306.9) | 53.4 (53.4-53.4) | 5.7x |
| indexOf_str 1000 | 280.0 (280.0-280.0) | 33.2 (33.2-33.2) | 8.4x |
| indexOf_str 10000 | 277.3 (277.3-277.3) | 31.2 (31.2-31.2) | 8.9x |
| indexOf_str 100000 | 277.0 (277.0-277.0) | 31.0 (31.0-31.0) | 8.9x |

Unchanged (control): `lastIndexOf` (228 to 443), `[...a]` (183 to 650). Not changed: this task did not touch them.

Small arrays (3 and 10 elements) are faster too, for every method. Peak memory is the same, except `slice` and `concat` of 100,000 elements: peak RSS is 29.6 MB to 38.9 MB for `slice` and 30.1 MB
to 43.0 MB for `concat`. The `concat` buffer is exact (the sizes are added first), and the peak stayed the same, so the buffer growth
is not the cause. Hypothesis (not checked): the collector starts late, because the copies are few large blocks, and the old loop made
many small steps.

Old device (CPUQuota=25%, 10,000 elements, wall seconds, one run each): `slice` 1.15 to 0.18, `concat` 1.97 to 0.32, `indexOf` 0.37 to
0.07, `includes` of a string 0.19 to 0.06.

Slow network and a dropped connection: not on this path.

Cost rows (`interp_load` loopfn, calls, fib, closures, objects; `object_load` new, add, slot, over, loop, push, get), base 2b0c4784 against
this branch, instructions of `tools/js/instr.sh` (minimum of 3), glibc only: every row is within 0.001% of the base (largest: +0.0001%).
The rows are not in `cost_rows.txt`, so `cost_matrix.sh` did not run them. The script `rows.sh` is in `~/.cache/10wh/fix/array-copy/`.

Page compare against the base binary (`cmp.sh`): `v_args.html` SAME, `fz_arr.html` SAME.

## Tests
`crates/vex/src/script_array_copy_tests.rs` (6 tests, 89 cases): holes with and without `Array.prototype[1]`, species subclass,
`constructor` changed, a getter that changes the array during the argument conversion, frozen source, sparse arrays, array-likes,
Proxy, a copy that is written later, collection after the copy, NaN, -0, int and double, rope and two-byte strings, BigInt. The
expected values come from the old code: all cases pass on both.

## Not tested / noticed
- `concat` obeys `Symbol.isConcatSpreadable`, which came with main. See below.
- Over 50 instructions for each element and not changed (other code paths): `[...a]` 183 to 650, `Array.from` 310 to 1,100,
  `toSpliced`, `with`, `toReversed` 110 to 780, `join` 200 to 880, `fill` 157 to 590, `reverse` 349 to 660, `lastIndexOf` 228 to 443.
  `lastIndexOf` could use the same scan with a backward loop.

## Miri
`cargo +nightly miri test -p bare-vex --lib -- --exact script::array_copy_tests::<name>`, one process for each test. All 6 pass with no Undefined Behavior. The sparse arrays in the tests went from 100,001 to 1,501 elements first, because Miri needs too long for the larger ones.

## After the merge with main

Main added `Symbol.isConcatSpreadable`. The block copy of `concat` now looks the symbol up on each source (`block_len`), with a look-up that
runs no user code. A source that has the symbol, or a Proxy, takes the old loop. New tests cover the symbol on an array, on an object, on
`Array.prototype` and as a getter that changes a source.

Whole page minus the empty page, 3 runs, spread at most 0.4%, main `2b8ec5738` against the merged branch:

| method, elements | before | after | gain |
|---|---|---|---|
| concat 3 | 5,221.9 M | 3,524.7 M | 1.5x |
| concat 100 | 2,049.6 M | 184.6 M | 11.1x |
| concat 10000 | 2,363.7 M | 109.9 M | 21.5x |
| slice 100 | 1,115.9 M | 130.2 M | 8.6x |
| slice 10000 | 1,384.7 M | 58.9 M | 23.5x |
| includes, not found, 100 | 364.3 M | 75.9 M | 4.8x |
| includes, not found, 10000 | 345.2 M | 51.3 M | 6.7x |
