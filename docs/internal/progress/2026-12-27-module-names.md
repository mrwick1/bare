# A module does not scan its list of names for each name

## Problem

The cost of an ES module grew with the square of its exported names. The page thread was blocked the whole time. Instruction counts of
`bare --run`, base `2b0c4784`:

- A barrel of 8,000 `export const` and a module that imports all of them: 2,839 M.
- One module with 20,000 exports: 4,632 M. The same code as a classic script: 746 M.

## Cause

Two linear scans for each name:

- `compile_module.rs`: `info.env_props.iter().any(..)` for each exported local.
- `module.rs`, `resolve_export`: a linear filter of `exports` for each name. `md_check`, `md_bind` and `md_namespace` call it for each
  import, each indirect export and each key of a namespace.

## Design

- Compile: a hash map (`FxMap`) of the keys that are in `env_props`. The Vec keeps its order, so the order of the environment's properties does
  not change.
- Module record (`ModRec`): `by_name: Box<[u32]>`, the indexes of `info.exports` sorted by name. `ModRec::export` does a binary search.
  A module with 8 exports or fewer has an empty index and keeps the linear scan, so the many small modules of a page pay nothing.
- The parser refuses two exports with one name (`duplicate export name`), so a name has at most one match. "First match wins" is the same
  rule.
- Memory: 4 bytes for each export of a big module. Built once in `md_add`, O(n log n).
- Rejected: a hash map for each module. It costs about 4 times the memory (key, hash and slot), it needs a hasher pass over each name, and a
  sorted index of `u32` reuses the names that `ModInfo` already holds.
- Not changed: `seen` in `resolve_export` (long only for deep star chains), `export_names` (`out.contains` for star exports) and
  `md_link` (`graph.contains`). See "Noticed".

## Results

Machine: archMachine (Ryzen 9 5900HX), shared with other builds, 3 runs per cell, median shown, spread in the raw files. Instructions of `bare --run` (`perf stat -e instructions:u`).
Pages and scripts: `~/.cache/10wh/fix/module-names/` (`mk.py`, `run.py`, `base.txt`, `new.txt`).

| Page | Base (M) | New (M) | Gain |
|---|---|---|---|
| barrel of 10 exports, imports all | 5 | 5 | same |
| barrel of 100 exports, imports all | 7 | 7 | same |
| barrel of 1,000, imports all | 73 | 32 | 2.3x |
| icon barrel of 1,000, page imports 20 | 39 | 26 | 1.5x |
| **icon barrel of 5,000, page imports 20** | 407 | 109 | **3.7x** |
| barrel 2,000 + importer of all | 163 | 59 | 2.8x |
| barrel 4,000 + importer of all | 648 | 113 | 5.7x |
| barrel 8,000 + importer of all | 2,839 | 224 | 12.7x |
| one module, 5,000 exports | 546 | 250 | 2.2x |
| one module, 10,000 exports | 1,905 | 498 | 3.8x |
| one module, 20,000 exports | 4,631 | 1,000 | 4.6x |
| classic script, 5,000 functions (control) | 190 | 190 | same |
| 400 small modules (`modwide-400`) | 70 | 70 | same |

Growth from 10k to 20k exports: base 2.4x, new 2.0x (linear). Peak RSS is the same on every row (18 to 51 MB). The base and new counts of
the 5,000-function classic script are equal, so the classic path did not change.

The realistic row is an icon or utility barrel with 1,000 to 5,000 exports. It gains 1.5x at 1,000 and 3.7x at 5,000. The gain comes
mostly above 2,000 names; below 100 there is no change.

Slow device (`CPUQuota=25%`, wall time, 3 runs): `bimp8000` 1.9 to 2.1 s before, 0.31 to 0.37 s after. `bm20000` 3.2 to 3.3 s before,
1.2 to 1.3 s after. `icon5000` 0.40 to 0.60 s before, 0.29 to 0.55 s after (noise from other builds on the box). `all1000` 0.10 to
0.16 s before, 0.11 to 0.12 s after. Slow network and a dropped connection: not on this path.

What is left: a profile of `icon5000` after the change is flat (malloc, page clears and `Level::find`, each under 7%). The module of 20,000
exports costs 1.3 times the classic script, down from 6 times.

## Cost rows

`examples/loader_load` (the only rows of `cost_rows.txt` that load modules), base `2b0c4784` against this change, glibc, minimum of 3 runs.
All 8 rows are within +0.11% and -0.11% (mean +0.010%), so none is over the +0.5% rule and the jemalloc runs did not start. `cost_rows.txt`
has no `interp_load` row, and the change does not touch the interpreter. Raw output: `~/.cache/10wh/fix/module-names/`.

## Tests

`crates/vex/src/module_names_tests.rs` (12 tests). `t` runs 43 tests and they pass. The edge cases pass on the old code too: ambiguous and shadowed star exports, a cycle of
`export *`, `export { a as b, a as c }`, a string export name, an indirect export of a namespace, the exact error text of a missing name (the
first bad name), `default` through a star, the dead zone of an exported `let`, and the order of the keys of a namespace by code unit
(a name outside the BMP sorts before U+E000). The sizes 1, 7, 8, 9, 10, 100 and 1,000 cover both sides of the index limit. One test counts the
comparisons of the search (`PROBES`, test builds only): 4 times the names gives under 6 times the steps. It fails on the old code, as it
must.

## Not tested

- The Test262 module folders (`language/module-code`, `language/import`, `language/export`). The checkout on this box is sparse (only `built-ins`) and not at the pinned commit. I did not change it, and the baseline file is not touched.
- A star chain that is deep and wide at once.

## Noticed, not changed

- `export_names` calls `out.contains` for each name that a star brings: quadratic for `export *` of a big module (the namespace of such a
  module). `md_namespace` is the only caller.
- `md_link` calls `graph.contains(&m)` for each module: quadratic in the number of modules (400 modules cost nothing yet).
- `resolve_export` allocates a `Box<str>` for each call to fill `seen`.
- `Level::find` (compile) is 5% of the 5,000-export module.
