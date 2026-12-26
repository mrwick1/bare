# The rectangles of an inline element: one index for each layout

Date: 2026-12-27. Base: 2b0c4784. Branch: `perf/10wh-find-rects`.

## Problem
An agent `find` over many links took time with the square of the page. A page script that calls `getClientRects()` or
`getBoundingClientRect()` on many elements had the same cost. The hypothesis of the report was true, and the script path is the
larger one.

## Cause
Every read of an element searched all fragments of the layout for that element:
- `border_box` (used by `Geo::client_rect`, `offsetWidth`, `visible_box` and more) filtered `layout.fragments` for each call.
- `element_rects` did the same scan, and then `with_pass` built a new `Idx` (a hash map of ALL fragments) for each inline element.
- A `br` or an empty inline made `with_pass` run the second layout (`uncull`) again for each read.

So N reads cost N x F (F = fragments).

## Design
- `Layout::of(node)` (`crates/layout/src/fragment.rs`). The index sits in the `Layout` value: `by_node: OnceLock<ByNode>`. The first
  call builds it. A new layout has no index, so a stale index cannot exist. No manual clear. Two flat arrays: `starts` (one offset for
  each node id up to the highest node with a fragment) and `places` (the fragment places, grouped by node, in layout order). Built by a
  counting sort in two passes: O(F + N). A read is O(fragments of the node).
- `Layout::plain: OnceLock<Box<Layout>>`: the layout that keeps every inline box. The first read that needs it builds it; later reads of
  the same layout use it and charge one step (as `layout_shared` does on a hit). A new page layout has no second layout.
- `border_box`, `element_rects` and `Idx` (`browser_rects.rs`) use `Layout::of`. `Idx` is now a thin wrapper.
- Memory of the index: 4 bytes for each fragment and 4 bytes for each node id up to the last one with a fragment, so at most
  4 x (F + N). At F = 10,000: under 80 KB if N <= F. At F = 100,000: under 800 KB. An unread layout has none.
  The old `Idx` was a hash map of Vecs and was built again for each inline element.
- Rejected: a cache owned by `Dom` or `Geo` with a key (styles address, revisions): needs a clear or a key check at each place that
  makes a layout, and can go stale. Also rejected: a `HashMap<u32, Vec<u32>>` inside the layout: 1 allocation for each node.
- The logic that decides when the shared layout is kept (`browser_scroll.rs`) is not changed.

## Measurements
Machine: archMachine (Ryzen 9 5900HX, shared with other builds, so wall times are upper bounds). Instruction counts: `perf stat -e instructions:u`,
`bare --run`, 3 runs for each cell (spread under 0.3%). Page: N links (`a`, or `div` for the block row) and one script that reads the
rect of each in one loop. Baseline: 2b0c4784 build; new: this branch (same flags: symbols, frame pointers).

| Page (links) | Reads | Before (M instr) | After (M instr) | Gain |
|---|---|---|---|---|
| 20 | `getBoundingClientRect` | 9.1 | 8.7 | 1.0x |
| 100 | same | 24.1 | 11.0 | 2.2x |
| 500 | same | 363.4 | 22.4 | 16x |
| 1,000 | same | 1,409.9 | 43.1 | 33x |
| 2,000 | same | 5,567.0 | 77.1 | 72x |
| 8,000 | same | 88,256.5 | 282.9 | 312x |
| 8,000 | `getClientRects` | 87,598.0 | 280.6 | 312x |
| 1,000 | `getClientRects` | 1,399.6 | 42.7 | 33x |
| 8,000 | block `div`, `getBoundingClientRect` | 910.0 | 270.7 | 3.4x |

RSS: 19 to 28 MB before, 19 to 28 MB after (no change at 8,000: 26 MB).

`find` through `bare-mcp`, table with one link per row, wall time of the call (3 runs, ms, before / after):

| Rows | `css=a` | `role=link` |
|---|---|---|
| 20 | 1 / 1 | 2 to 7 / 1 |
| 100 | 5 / 1 to 2 | 8 to 11 / 1 |
| 500 | 95 to 102 / 4 | 94 to 99 / 5 to 7 |
| 1,000 | 379 to 399 / 7 | 386 to 407 / 8 |
| 2,000 | 1,261 to 1,465 / 14 to 15 | 1,583 to 1,763 / 14 to 15 |
| 8,000 | 24,414 to 44,307 / 34 to 53 | 40,381 to 48,168 / 46 to 48 |

Realistic row (a list or admin table with 100 to 1,000 links): `find` goes from 5 to 400 ms to 1 to 8 ms (about 50x at 1,000
rows). A script that reads 1,000 rects goes from 1.4 G to 43 M instructions.

Old device (`CPUQuota=25%`, wall time of `bare --run`, script page): 100 links 167 -> 105 ms; 1,000 links 830 -> 119 ms; 2,000 links
3,412 -> 168 ms.

Network, storage: not on this path.

## Tests
`crates/bare/src/browser_rects_index_tests.rs`. The 10 behavior tests (a line that wraps over 3 lines, nested inline elements, a
scroller and a scroll, a change of text between two reads, a change of style, hidden elements, ranges, `br` and empty `span` with a
change and a new window size between reads, a loop over many elements, an inline in a child frame) pass on the old code and on the new
code. The 2 count tests check that N reads of one layout build the index once, and that many reads of `br` run the second layout once.
`t` on the changed files: 32 passed, 2 ignored.
Byte-for-byte: `find` output of the old and the new `bare-mcp`, 11 queries on 13 pages (the table page and the fixtures of
`tools/fixtures/agent-eval` and `crates/paint/tests/fixtures`): 143 of 143 equal.

## Cost rows
`tools/js/cost_matrix.sh -g 'layout|rect|session_load'`, both trees at default release flags, glibc, minimum of 3 runs. The grep
matches 6 rows. Limit +0.5%. All rows pass under glibc (jemalloc skipped by the script): `table-fixed-layout` 20000 +0.023%, 200000
+0.024%; `session_load` chain 1 -0.021%, chain 10 -0.067%, heavy 1 -0.018%, heavy 10 +0.005%. No row is over the rule, so nothing
goes to `cost-debt.md`. (`perf` needs root here: a wrapper ran `sudo -n perf`.)

## Not tested
- Miri (no unsafe code changed).
- The second layout now charges 1 step on a repeat read (the full charge before). This follows `layout_shared`. A script that
  reads many `br` rects spends less of its step budget than before.
- Real sites. Only generated pages and the repo fixtures.

## Noticed, not changed
- `text_at` (`browser_rects.rs`) still scans the fragments for the first box of an ancestor: one scan for each call, not one for each element.
- `browser_ui.rs` takes `fragments` out of `f.layout` before it assigns a new layout. The index is never read in between.
  A debug assertion in `Layout::of` checks that the count of fragments did not change.
