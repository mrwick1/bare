# The name of a control does not walk the document

## Problem
A snapshot, a find and an act read the name of each control. On a page with labelled fields the time grew with the square of the page.
Base: 2b0c4784. 4,000 `<label for>` + `<input id>` pairs: a snapshot took 700 to 790 ms. 16,000 pairs took 10 to 11 s.

## Cause
- `Cx::labels` walked the whole tree of the control for `<label for=ID>`, once per control with an id.
- `Cx::by_id` walked the document for each `aria-labelledby` token.
- `outline` (`snap.rs`): a run of 8 or more links with no row above it that has a ref was scanned again from each of its rows. The search for the row above (`root`) also ran for every row, and went back to the start when no row had a lower depth.

## Design
- `Cx` holds two lazy maps. `ids`: id to the first element with it, from the document root, built at the first `aria-labelledby`. `fors`: per tree root, `for` to its labels in tree order, built at the first control with an id in that tree. Both are one walk. The same walks as before, so shadow trees, detached trees, "first match wins", empty ids and the wrapping-label rule stay.
- A `Cx` lives for one `inspect` call (one snapshot, find or act step). It never outlives a document change. No path makes one per node.
- `outline`: the `root` search runs only for a run of `FOLD` or more. A run with no `root` is written as single lines in one pass. The next rows of the run would find the same `root` (the rows between have the same depth), so the output is the same.
- Rejected: a document-wide index kept across calls. It needs invalidation on each DOM change. The per-`Cx` map needs none.

## Result
Machine: archMachine (Ryzen 9 5900HX), shared with other builds, `bare-mcp` release build with symbols, one snapshot or find through MCP. 3 runs each; the range is min to max, wall ms (cpu ms is the same within 10 ms).

| page | call | fields | before | after |
| --- | --- | --- | --- | --- |
| label | snapshot | 20 / 100 | 0 to 3 / 2 | 0 / 1 |
| label | snapshot | 1,000 | 55 to 60 | 4 |
| label | snapshot | 4,000 | 687 to 791 | 22 to 23 |
| label | snapshot | 16,000 | 10,254 to 11,179 | 397 to 451 |
| label | find role=textbox | 1,000 / 4,000 / 16,000 | 43 to 57 / 756 to 786 / 9,706 to 10,933 | 4 to 6 / 36 to 38 / 758 to 785 |
| label | act scroll | 1,000 / 4,000 / 16,000 | 41 to 44 / 620 to 780 / 9,300 to 13,147 | 6 to 7 / 43 to 45 / 407 to 481 |
| label | act scroll | 20 / 100 | 1 to 4 / 2 to 3 | 1 / 1 |
| lby | snapshot | 1,000 / 4,000 | 27 / 406 to 413 | 3 to 5 / 32 to 34 |
| mix | snapshot | 1,000 | 54 to 77 | 14 to 16 |
| link (flat) | snapshot | 8,000 | 452 to 502 | 10 to 13 |

The realistic row is a form or an admin grid of 100 to 1,000 fields. At 1,000 labelled fields a snapshot, find or scroll falls from about 40 to 60 ms to 4 to 7 ms (about 10x). At 100 fields both sides are 1 to 2 ms: no gain, no loss. 20 fields: no change.
At 16,000 fields the rest (400 to 780 ms) is not from this code. It grows faster than linearly (4,000 to 16,000: 18x for 4x). Hypothesis: another pass. Not looked at.

## Tests
- `crates/drive/tests/snap_names_tests.rs` (+ 5 `snap_names_*.txt` files): duplicate ids, two labels in order, a wrapping label with `for`, empty `for` and id, labels in a shadow root and outside it, `aria-labelledby` with many and missing tokens, a name that changes between two snapshots, link runs with and without a root, a changed link. The expected text came from the old code, and the new code gives the same text.
- `crates/drive/src/locate_names_tests.rs`: counts the nodes that the walks visit for 20 and for 400 controls. Linear growth passes. A walk per control fails.
- Compared 84 bodies (snapshot, full, mode all, find textbox, button and link) on old and new binaries: 6 generated pages (label, lby, mix, link, btn) and 8 pages of `tools/fixtures/ui`. Byte for byte the same (port removed).

## Not tested
Miri (no unsafe changed). Cost-matrix rows (not asked). Slow network, dropped connection: not on this path. CPU-limited old-device run: wall time is cpu bound and scales with the cpu numbers above.

## Measured again on main

Main got its own fix for long runs of links (`above` in `outline`), so that part of this change is gone. The rest stays. `bare-mcp`, 3 runs, ms, snapshot / find: 1,000 fields 39 / 39 → 2.5 / 1.9; 4,000 fields 595 / 593 → 11 to 17 / 13; 20 fields and 8,000 links are the same. The text of each answer is equal.
