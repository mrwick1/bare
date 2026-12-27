# Typed arrays: copy with a type change, and sort, in one pass over the bytes

## Problem

The task named `Uint8Array.fill` (112 ms for 10 MB) and `indexOf`. PR #1497 (`perf/10wh-iterate`, open) already fixes `fill`, `indexOf`, `lastIndexOf` and `includes` with one buffer lookup. This change does not touch them.

I measured every element loop of `bi_typed.rs` on main (36c58101). Table in ns for each element, 1,000 to 10,000,000 elements, old binary `~/.cache/10wh/bin/bare`, release:

| Operation | ns/element | What it is |
| --- | --- | --- |
| `fill`, `indexOf`, `lastIndexOf`, `includes` | 7 to 16 | fixed by #1497 |
| `set(other type)`, `new T(typed of other type)` | 13 to 25 | per element `View::read` and `View::write`: fixed here |
| `sort`, `toSorted` | 13 to 31 | same read and write loops around a native sort: fixed here |
| `set(array)` | 38 to 50 | a property get and a conversion for each element: not a byte copy |
| `join` | 76 to 100 | number to text for each element: not a byte copy |
| `T.from(typed)` | 170 to 190 | generic iterator protocol: not fixed |
| `every` and other callbacks | 45 to 100 | script calls |
| `set(same type)`, `copyWithin`, `subarray`, `at`, `reverse` | under 1.5 | already `memmove` or a swap |
| `slice`, `with`, `toReversed`, `new T(same)` | 0.5 to 8 | one `memmove`; the cost is the result cell (page faults and zeroing, about 0.5 to 0.9 ns per byte): not an element loop |

The page and the script are in `~/.cache/10wh/fix/typed-fill/` (not in the repo).

## Cause

`copy()` (used by `set(typed)` and `new T(typed)`) and `sort` read each element with `View::read` and wrote it with `View::write`. Each call finds the buffer again from the object slots and checks the bounds. `Element::read` and `write` also copied each element with a `memcpy` of a width that is not known at compile time, and `write` called `fmod` (`Realm::to_int32`) even for values that fit in 32 bits.

## Design

- `read_run` and `write_run` in `bi_typed.rs`: one buffer lookup for a run of elements, then a loop over `chunks_exact` of the bytes. When the bytes are not all there (shared buffer, detached buffer, or a buffer that a script shrank), they fall back to the old one-element calls. So the results for these cases are the old ones by construction.
- `copy()` of two different element types: runs of 4,096 elements (a 32 KB buffer of bits). When both views are on the same buffer (or the same shared block), the whole source is read before the first write, as the spec says and as the old code did.
- `sort`: one `read_run` for the whole array, the native sort, one `write_run`. The write skips what is out of bounds after a comparator that resized or detached the buffer (checked by tests).
- `Element::read` and `write`: `match` on the width for 1, 2, 4 and 8 bytes (no `memcpy` call), `#[inline(always)]` so the loop does not call them for each element, and `n as i32` when `|n| < 2^31` (the same value as `to_int32`; NaN, infinities and large values still go to `to_int32`). Big-endian keeps the old generic code.
- No `unsafe`. The conversions run before the bounds are read again, as before. The code has no `charge` call in these loops (typed arrays never had one); the loop work per element is still linear.

Rejected: a raw `memcpy`-like conversion per pair of types (144 loops). It adds code for little gain over one inlined `match`.
Rejected: a separate integer sort for integer types. The native sort already dominates (about 200 of the 209 instructions for each element at 1,000,000 are the sort and the result copy); hypothesis: the gain is small.

## Results

Machine: archMachine (Ryzen 9 5900HX). Old: `~/.cache/10wh/bin/bare` (2b0c4784, release, symbols). New: this branch, same flags. Data: random bytes 0 to 255 as values (`crypto.getRandomValues`), `T` = Uint8Array and Float64Array; the other type is Float64Array and Int32Array.

Instructions per element (`instructions:u`, page with no operation subtracted, 2 runs, spread 0 in cells that matter; max spread of a whole page 21 M of 840 M), old to new:

| Operation | N=16 | N=1,000 | N=1,000,000 | N=10,000,000 |
| --- | --- | --- | --- | --- |
| Uint8 `set(Float64Array)` | 398 to 160 | 305 to 37 (8.1x) | 303 to 35 (8.6x) | 303 to 35 (8.6x) |
| Uint8 `new Uint8Array(Float64Array)` | 496 to 258 | 307 to 40 (7.8x) | 303 to 35 (8.6x) | 303 to 35 (8.6x) |
| Float64 `set(Int32Array)` | 334 to 158 | 241 to 35 (6.8x) | 239 to 33 (7.2x) | 239 to 33 (7.2x) |
| Float64 `new Float64Array(Int32Array)` | 436 to 261 | 246 to 41 (6.0x) | 239 to 33 (7.2x) | 239 to 33 (7.2x) |
| Uint8 `sort` | 994 to 711 | 571 to 273 (2.1x) | 507 to 209 (2.4x) | 505 to 209 (2.4x) |
| Uint8 `toSorted` | 656 to 387 | 562 to 268 (2.1x) | 502 to 210 (2.4x) | 501 to 209 (2.4x) |
| Float64 `sort` | 919 to 708 | 494 to 262 (1.9x) | 428 to 197 (2.2x) | 426 to 196 (2.2x) |
| Float64 `toSorted` | 588 to 383 | 485 to 259 (1.9x) | 422 to 197 (2.1x) | 420 to 195 (2.2x) |
| `set(same type)`, `slice` (control) | no change | no change | no change | no change |

Wall time in ns per element (`build-queue alone`, quiet machine, 3 runs, spread under 3% for the old binary and for Uint8; the new Float64 rows vary up to 2x between runs (page faults), so read them as an upper bound), old to new:

| Operation | N=1,000 | N=1,000,000 | N=10,000,000 |
| --- | --- | --- | --- |
| Uint8 `set(Float64Array)` | 14.9 to 1.8 | 14.9 to 1.6 | 14.9 to 1.7 |
| Uint8 `new Uint8Array(Float64Array)` | 15.7 to 2.4 | 15.3 to 2.1 | 15.3 to 2.1 |
| Float64 `set(Int32Array)` | 12.4 to 2.0 | 12.3 to 2.1 | 12.3 to 1.9 |
| Float64 `new Float64Array(Int32Array)` | 18.0 to 7.6 | 15.8 to 5.6 | 15.6 to 5.2 |
| Uint8 `toSorted` | 35.4 to 14.2 | 31.7 to 10.4 | 36.2 to 14.8 |
| Float64 `toSorted` | 29.6 to 18.3 | 23.7 to 13.0 | 28.2 to 17.6 |

The `new Float64Array(...)` rows keep 3 to 5 ns of cost for the 8-byte result cell (see `slice` and `with` in the problem table). Realistic row: `set` of 1,000,000 values between types, 15 ms to 1.7 ms (Chrome is about 1 ms; not measured here).

A JS loop that reads and writes `a[i]` (150,000 turns, 3 runs): Uint8Array 283.0 M to 268.7 M, Float64Array 271.0 M to 268.2 M, Int32Array 282.6 M to 271.1 M instructions. `Element::read` and `write` are cheaper, so this path got 1 to 5% cheaper, not slower.

Cost gate, `interp_load` (`instructions:u`, 3 runs, old / new, both at 36c58101): loopfn 1000000 281,385,561 / 281,385,279; calls 300000 175,775,245 / 175,775,530; fib 27 253,609,268 / 253,609,418; closures 300000 536,132,552 / 536,132,944; objects 300000 217,799,082 / 217,799,350. All within +-0.001%. The change does not touch the interpreter loop.

Peak memory: `copy()` of two buffers needs a 32 KB buffer, not an array of all elements. A copy inside one buffer needs the same 8 bytes for each element as before (`Vec<u64>`). `sort` is unchanged (one `Vec<u64>`).

Not on this path: slow network, storage. Old device (CPU quota): not run (the change removes work).

## Tests

`bi_typed_convert_tests.rs`. The expected values come from the old code (the tests were run on the old code first and all gave the same text).

- every pair of 10 element types (100 pairs): `set` at an offset, `new T(s)`, `T.from(s)`, with -0, NaN, infinities, 255.5, 65519 and 65520 (Float16 rounding), 2^32+3, 1e10: digest of all rows and 11 rows in full.
- BigInt: BigInt64 and BigUint64 copy bits; a Number and a BigInt array refuse each other.
- aliased buffers: Uint8 to Uint16 overlap, Float64 to Uint8 overlap, Int16 to Float32 overlap, offset, range errors, empty.
- SharedArrayBuffer (destination, source, both, same block), length-tracking views, an offset that resizes or detaches the buffer.
- `sort` and `toSorted` on 12 element types (NaN, -0, BigInt limits, default and comparator order), empty, one element, a subarray, Float16.
- `sort` with a comparator that shrinks, detaches or grows the buffer.

Test262: `built-ins/TypedArray`, `TypedArrayConstructors`, `ArrayBuffer`, `SharedArrayBuffer`: 2,524 tests, old and new both 2,524 pass, no difference in the result files.
`t` (28 tests that cover the changed files) and `cargo test -p bare-vex --lib -- bi_typed bi_buffer shared_memory bi_bigint_typed bi_atomics` (42 tests) pass.

## Not fixed (listed)

- `set(array)`, `join`, `T.from(typed)` and the callbacks: see the problem table. `T.from(typed)` (180 ns) could use a fast path like the one of #1497 for arrays, when the iterator of the source is the original one.
- The result cell of `slice`, `with`, `toReversed` and `new T(same)`: 0.5 to 0.9 ns for each byte (page faults and zeroing of a large cell). Not an element loop.
- `sort` of a typed array is now mostly the native sort (about 200 instructions for each element at 1,000,000).
- Slice with a species of another type still copies one element at a time: the spec makes that order visible when the two arrays share a buffer.

## Not tested

- Miri: no `unsafe` in the change.
- Big-endian: the old generic code runs there. Not run.
- Float16 and Uint8Clamped through the new `write`: covered by the pair test, not measured.
- An old device (CPU quota).
