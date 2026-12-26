# 2026-12-27: `shift`, `unshift` and `splice` move a dense array as one block

## Problem

A queue in JS (`while (a.length) a.shift()`) costs O(n) per call with a large constant. Measured on 2b0c4784: `shift` until empty costs 17,525 M instructions at 10,000 items and 279,575 M at 40,000 items. That is about 350 instructions for each moved element. `unshift` and `splice(mid, 1)` cost the same. The IndexedDB shim of bare (`idb`) spends most of its time in `bi_array::shift`.

## Cause

`shift`, `unshift` and `splice` in `crates/vex/src/bi_array.rs` follow the specification text. Each moved element goes through `has_at`, `get_at` and `set_at`: three calls, each with its own flag tests. The cause in the task was right.

## Design

Data structures: no change. The elements of a dense array are one `Elements` record (`object.rs`). `Value::HOLE` marks a missing element. Slots at or above `len` are holes.

New method `Obj::move_dense(src, dst, cnt, lo, hi)`. It copies `cnt` values with one `ptr::copy` (memmove) inside the record. It does so only when the array is dense, the range `lo..hi` is inside the capacity, and no value in `lo..hi` is a hole. Otherwise it returns false and changes nothing.

Callers (`move_run` in `bi_array.rs`) replace the part of each specification loop that only copies existing own data:

- `shift`: all of the loop (move `1..len` down by 1).
- `unshift`: the loop runs its first `n` steps as before. These steps write new indexes, so a setter on a prototype can see them. The other steps move `0..len-n` up by `n`.
- `splice`, fewer items than removed: all of the move loop.
- `splice`, more items than removed: the first `n - count` steps run as before (new indexes). The rest is one move.

The test for the receiver is the same as for `plain`, plus `F_ARGS | F_HOST | F_LAZYM`. The check runs after `species_create` and after the copy of the removed elements, so user code that changed the array is seen (a changed array with a hole goes to the old loop). The generic code still runs the deletes of the vacated slots, the writes of the items and `set_len`. These are O(1) for `shift` and `unshift`.

Why no check of the prototype chain: a hole needs the chain, so a range with a hole takes the old loop. A range without holes reads and writes own data only, so no prototype matters. In the browser `Object.prototype` has `F_LAZYM`. A first version used the proof of `clean_array_push_prototypes`. It failed there and gave 0% gain, so it is removed.

GC barrier: none. `Rec::put` and `set_element` have none today. The design for generations (`design-gc-generations.md`, section 6) says that a copy inside one record moves existing edges and needs no barrier. When a barrier exists, `move_dense` is one more choke point. Add the dirty mark for the record there.

Complexity: still O(n) per call, with about 7 instructions per moved element (40,000 items: 5,787 M for 40,000 shifts, 8e8 moved elements). The hole scan costs about as much as the memmove.

Rejected, or later: an offset at the front of the record (V8 left-trim). It makes `shift` O(1), but it changes the record layout, `len`, `cap`, `vals()` and the collector scan. The cost that is left at 100,000 items is 40,122 M instructions and 7.9 s wall (1 run, new build). That is 40,000 M for a queue of 100,000 items that is drained once. A drain of 1,000 items costs 12 M. The offset is worth doing only if a real page drains more than about 50,000 items.

## Measurements

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Pages: `~/.cache/10wh/fix/array-shift/pages`, script `measure.py` in the folder above. Command: `perf stat -e instructions:u bare --run URL` with `BARE_DATA_DIR=`. Base: `~/.cache/10wh/bin/bare` (2b0c4784). New: this branch, release build with symbols. 3 runs for each cell, spread (min-max) in brackets. The 40,000 rows and the 100,000 row are 1 run. Wall time is the median and an upper bound: other agents built at the same time. Peak RSS was 17-21 MB in all rows, base and new.

| Case | N | Base instr | New instr | Gain | Base wall | New wall |
| --- | --- | --- | --- | --- | --- | --- |
| shift | 100 | 7.1 M [7.1-7.1] | 5.4 M [5.4-5.4] | 1.3x | 0.02 s | 0.01 s |
| shift | 1,000 | 182.8 M [182.8-182.8] | 12.0 M [12.0-12.0] | 15x | 0.02 s | 0.01 s |
| shift | 10,000 | 17,524.7 M [17,524.7-17,524.7] | 415.1 M [415.1-415.1] | 42x | 1.12 s | 0.06 s |
| shift | 40,000 | 279,575.1 M (1 run) | 5,786.6 M (1 run) | 48x | 21.2 s | 1.70 s |
| unshift | 100 | 6.9 M [6.9-6.9] | 5.3 M [5.3-5.3] | 1.3x | 0.10 s | 0.07 s |
| unshift | 1,000 | 181.8 M [181.8-181.8] | 10.3 M [10.3-10.3] | 18x | 0.13 s | 0.06 s |
| unshift | 10,000 | 17,567.2 M [17,567.2-17,567.2] | 361.4 M [361.4-361.4] | 49x | 2.09 s | 0.18 s |
| unshift | 40,000 | 280,853.8 M (1 run) | 5,480.5 M (1 run) | 51x | 22.9 s | 0.60 s |
| splice(mid,1) | 100 | 6.8 M [6.8-6.8] | 6.0 M [6.0-6.0] | 1.1x | 0.03 s | 0.03 s |
| splice(mid,1) | 1,000 | 100.4 M [100.4-100.4] | 14.2 M [14.2-14.2] | 7x | 0.03 s | 0.03 s |
| splice(mid,1) | 10,000 | 8,959.9 M [8,959.9-8,959.9] | 307.3 M [307.3-307.3] | 29x | 0.84 s | 0.06 s |
| splice(mid,1) | 40,000 | 142,112.1 M (1 run) | 3,626.5 M (1 run) | 39x | 11.9 s | 0.48 s |
| queue (shift, push 2) | 1,000 | 182.8 M [182.8-182.8] | 12.0 M [12.0-12.0] | 15x | 0.05 s | 0.03 s |
| queue (shift, push 2) | 10,000 | 17,457.1 M [17,457.1-17,457.2] | 347.5 M [347.5-347.5] | 50x | 1.47 s | 0.09 s |
| idb (puts in one transaction) | 500 | 89.7 M [89.6-89.7] | 47.0 M [46.9-47.0] | 1.9x | 0.04 s | 0.04 s |
| idb | 2,000 | 833.0 M [832.8-833.1] | 148.8 M [148.8-149.0] | 5.6x | 0.10 s | 0.07 s |

The realistic rows are the queue at 1,000 (15x) and the IndexedDB case at 500 to 2,000 puts (1.9x to 5.6x). The empty page costs about 1.2 M instructions in each cell. A small input (100 items) did not get slower: 5.4 M against 7.1 M.

Slow device: `systemd-run --user --scope --slice=winhunt.slice -p CPUQuota=25%`, wall time, 3 runs (median).

| Case | N | Base wall | New wall |
| --- | --- | --- | --- |
| shift | 1,000 | 0.19 s | 0.10 s |
| shift | 10,000 | 6.58 s | 0.40 s |
| idb | 500 | 0.15 s | 0.11 s |

Not on this path: slow network, dropped connection. The change touches no network and no storage code.

## Tests

- `crates/vex/src/script_array_move_tests.rs`: 7 tests, 72 cases. They cover holes, `new Array(5000)` (length above capacity), growth of the capacity, frozen, sealed, not-extensible and not-writable `length`, accessor elements, sparse arrays, array-likes, `arguments`, Proxy, indexed setters and getters on `Object.prototype` and `Array.prototype`, user code in `rel`/`to_int` and in the species constructor that changes the array (length, freeze, push), a species result that is the array itself, and new indexes that hit a setter on a prototype. All 7 pass on the new code. They passed on the old code (2b0c4784) before the length of the three `new Array(1000000)` cases went down to 5000; the version with 5000 ran on the new code only.
- `t`: 195 passed, 1 ignored.
- test262, `built-ins/Array/prototype/{shift,unshift,splice}`, 123 files, runner `test262_run` with `test262-js2-skip.txt`, suite checkout `3bdf15a` (not the pinned `e4fbf577`: the pinned checkout was not on this machine): base 117 PASS, 6 SKIP, 0 FAIL; new 117 PASS, 6 SKIP, 0 FAIL; the result lines are identical.
- Cost rows: `interp_load` runs bytecode micro loops with no array method. Counts of `instructions:u`, minimum of 3 runs, base against new: loopfn 1000000 281,385,712 / 281,385,029; calls 300000 175,774,746 / 175,775,548; fib 27 253,609,198 / 253,609,223; closures 300000 536,132,279 / 536,132,878; objects 300000 217,799,008 / 217,799,224. All within +-0.001%. `cost_rows.txt` has no row of `interp_load`, so `cost_matrix.sh -g interp_load` has nothing to run; the counts above are direct.
- Miri: all 7 tests pass, one process per test (section "Miri" below).

## Not tested

- The full `cost_matrix.sh` (one row of the Vex `js2_*` examples was not run), jemalloc counts.
- The pinned test262 revision, and any directory of test262 other than the three.
- A Proxy receiver: the tests check the results only. Hypothesis: a Proxy is not an indexed object, so it never reaches `move_dense`.
- Memory failure in the middle of a call: `move_dense` allocates nothing. The generic steps that grow the array allocate as before.
- A GC between the generic steps and the move: no collection runs inside `move_dense`, and the generic steps are unchanged.

## Noticed, not changed

- `set_len` on `Obj` (`object.rs`) writes a hole into every slot from the new length to the capacity. A queue that drains one item at a time pays that loop on each `set_len`. It is about 1 store for each slot. Hypothesis: it is a large part of the 7 instructions for each moved element above. It was not measured alone.
- `shift` still calls `del_at`, `set_len` and `get_at` through the generic helpers (O(1) each).

## Miri

`cargo +nightly miri test -p bare-vex --lib -- --exact script::array_move_tests::<name>`, one process per test, on the commit before this file. All 7 pass with no Undefined Behavior. Hypothesis: the only warning is "integer-to-pointer cast", which comes from code that this change does not touch.

| Test | Result | Time |
| --- | --- | --- |
| shift_moves_values_and_holes | ok | 281 s |
| shift_other_receivers_keep_the_generic_path | ok | 306 s |
| unshift_moves_values_and_grows | ok | 300 s |
| splice_moves_values_and_holes | ok | 385 s |
| splice_checks_the_array_after_user_code | ok | 44 s |
| splice_species_user_code_is_seen | ok | 141 s |
| new_indexes_still_ask_the_prototype_chain | ok | 36 s |
