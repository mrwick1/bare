# String search reads the text in place

## Problem
`indexOf`, `lastIndexOf`, `includes`, `startsWith` and `endsWith` copied the whole text to a `Vec<u16>` on each call. A parser that calls `s.indexOf(',', p)` in a loop costs O(n) per call, so O(n²) in total.

## Cause
`Realm::units` in `crates/vex/src/bi_string.rs` made the copy. Confirmed.

## Design
- `Probe` (First, Last, At, EndsAt) and `probe::<T>` run on `&[u8]` or `&[u16]` of the flat text. `probe_str` picks the form from `Str::chars()`.
- The needle is a flat `Str` too. When the forms differ, the needle (small) converts to the text form. A wide needle with a unit above 0xFF is never in a narrow text: no match, no scan.
- `First` scans for the first unit of the needle, then compares. Cost O(n) once for the whole loop, not per call.
- All arguments convert first. Then text and needle are flattened (a rope flattens once; `flatten` keeps the flat copy on the rope). Nothing allocates while the borrow lives.
- `trim`, `trimStart` and `trimEnd` scan `Chars` in place and cut one substring. They no longer copy the text.
- Rejected: `memchr` (not a dependency of bare-vex; no new dependency). Rejected: a two-way or Boyer-Moore search (the cost is the copy, not the compare; needles are short).

## Measurements
Machine: archMachine (Ryzen 9 5900HX), shared with other builds, `perf` `instructions:u`. 3 runs per cell. Base 2b0c4784 against this branch. Page: `~/.cache/10wh/fix/string-search/`. Spread: under 1% in every cell except base `inc_short` (2367M to 2417M).

| Case | Base (M instr) | New (M instr) |
|---|---|---|
| indexOf loop, 100 chars | 4 | 4 |
| 1,000 chars | 7 | 4 |
| 10,000 chars | 317 | 5 |
| 40,000 chars | 4,975 | 10 |
| 200,000 chars (100,000 matches) | about 620,000 (47 s, from the task) | 35 |
| Cyrillic 10,000 chars | 297 | 5 |
| Cyrillic 40,000 chars | 4,655 | 11 |
| Cyrillic 200,000 chars | not run | 37 |
| `startsWith('ba', i)` x1000, 200,000 chars | 12,416 | 15 |
| `includes` on 10 chars, 1,000,000 calls | 2,367 to 2,417 | 1,411 |

Wall time (median of 3): 40,000 chars 0.78 s to 0.03 s. 25% CPU quota, 40,000 chars: 1.54 s to 0.03 s. Peak RSS unchanged (about 18 MB). Not on this path: network, storage.

Cost rows (kilo-instructions, 3 runs, same on both sides): `interp_load` loopfn 842,385, calls 583,525, fib 253,609, objects 724,654. `string_load` append 167,917, short 19,896. `string_load atom` 243,412 to 242,277 (-0.5%).

## Tests
`crates/vex/src/bi_string_search_tests.rs`: a model test with fixed seeds (narrow and wide texts and needles, all four form pairs, positions -2 to len+1), the edge cases (empty needle, NaN, infinite, lone surrogates, rope, RegExp TypeError, coercion order with GC) and a `trim` model. The behavior tests pass on the old code too (the expected text came from the old code). `t` passes.

## Not tested
- Test262 `built-ins/String/prototype/*`: there is no checkout on this box.
- Miri: no `unsafe` code changed.
- A text near MAX_LEN.

## Left as is (still call `units`)
`split`, `at`, `charAt`, `codePointAt`, `repeat`, `padStart`, `padEnd`, `toUpperCase`, `toLowerCase`, `normalize` and the others. `split` and `charAt`/`codePointAt` (line 143 and below) read a small part of a long text only with a limit or an index: worth a follow-up. `find` and `pattern` stay for `replace` (`bi_string_regexp.rs`).
