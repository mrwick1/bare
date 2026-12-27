# A read after an edit that moves a box lays out only the changed part

2026-12-27. Branch `perf/kept-script-layout`, on top of [the change that keeps the layout when no box moves](2026-12-27-layout-damage.md) (PR #1480).

## The problem

A script changes a text or a width, and then reads `offsetHeight` or `getBoundingClientRect`. Each such pair laid out the whole page. A window frame did not: it reuses the clean blocks of the last layout (`keep.rs`). And in both, nothing inside a flex or grid container was reused, and most pages have one around all their content.

## Design

- `Dom::layout_shared` keeps the results of its last layout. A restyle in place does not drop the shared layout any more. It writes the changes in a log (`Shared::update`), and the next read lays out with the old results and the dirty boxes of the log.
- A page that is read one time pays nothing: a layout keeps its results only after the page changed in place since the layout before it. The log holds 4,096 changes. Past it, the page is laid out as before.
- Some styles read a box that is far from the change: counters, quotes, `attr()` in `content`, `::first-letter` and `::first-line`. A page with one of them is laid out in full (`reads_far`).
- A flex or grid item that did not change takes its result from the layouts before (`keep_items.rs`). The key is the one that `memo.rs` uses inside one layout: the space, the width and height that the container gives, the call depth and the list number. Only the outermost clean item is kept, at most 2^18 fragments, and a result that 16 layouts did not use is dropped.
- An item that changed is laid out, and its clean block children come from the last layout. A container lays an item out two times, at its natural height and at the stretched one. A block with no percent height gives the same result in both (`Rec::free`).
- The content widths (min-content and max-content) of clean boxes stay too. A flex row measures its items at each layout.
- Other designs: a layout tree with a cache on each box, as Chrome has (much more memory, and a new layout engine), and a memo by content hash (the hash costs a walk of the page at each read).

## Errors that the tests found in the old layout

The random tests compare a layout that reuses results with a new one. They found three errors in the new one, all older than this change:

- A list inside an inline-block, a float, a table or a flex container in a list item gave its last number to that item.
- A list item in an inline box, or in a table with no cell, had the number of the list item before it in the page.
- An `inside` marker moved two times with a `position: relative` box around it when a container laid that box out two times.

## Cost

archMachine (Ryzen 9 5900HX), shared with other builds, release build, `perf stat -e instructions:u`, 3 runs for each cell, spread below 0.1%. A page of N rows, then 100 times "edit row 7, read `u.offsetHeight`". Millions of instructions for the whole run. Base: `cc667a61` with #1480.

| Page | N | Before | After |
|---|---|---|---|
| no edit | 4,000 | 141.7 | 142.1 |
| `data-*` edit | 4,000 | 206.6 | 207.2 |
| text, blocks | 100 | 85.0 | 38.0 |
| text, blocks | 1,000 | 713 | 239 |
| text, blocks | 4,000 | 2,805 | 905 |
| width, blocks | 4,000 | 2,873 | 973 |
| text, blocks in a flex item | 4,000 | 3,976 | 1,315 |
| text, blocks in a grid item | 4,000 | 4,005 | 1,341 |
| text, each row is a flex item | 4,000 | 4,487 | 2,169 |
| width, flex rows in a flex column | 4,000 | 5,526 | 2,148 |
| text, flex cards in a grid of 4 columns | 4,000 | 7,991 | 4,670 |

Peak RSS: 22 to 30 MB. Pages of blocks are within 1 MB. A page where each of 4,000 rows is an item takes 3 to 4 MB more.

Live sites, 12 seconds each, 1 or 2 runs. The pages change between runs, so the cost of one script layout is the number to compare:

| Site | Layouts that reuse | Before, each | After, each |
|---|---|---|---|
| Stripe | 842 of 861 | 34.5 M | 5.1 M |
| BBC | 15 of 21 | 23.2 M | 9.1 M |
| YouTube | 53 of 219 | 13.8 M | 11.8 M |
| GitHub, Reddit, Wikipedia, MDN | 0 to 2 | same | same |

On the sites of the last row almost each layout follows a full cascade, which still drops the layout.

Cost rows against `466fbae6` with #1480 (`cost_matrix.sh -g 'geometry_load|style_load|scroll_load|cssom_load|attr_load|table-fixed'`, 30 rows, the minimum of 3 runs): no row is over the rule. The largest are `cssom_load computed 10` (+0.53% glibc, +0.44% jemalloc) and `geometry_load stretch 1` (+0.51%, +0.49%). The mean is +0.13%.

## Checks

- `keep_items_tests.rs`: random edits on nested flex, grid, table, float, positioned and scrolling boxes, each compared with a full layout. 1,360 seeds by hand, 150 edits each: no difference.
- `browser_kept_read_tests.rs`: random edits through scripts, compared with a page that lays out all. 210 seeds by hand, 60 edits each: 7,784 layouts reused results, no difference.
- Each guard was taken out of the code to see a test fail. The limit of the log is the exception: it bounds memory and time, and changes no result.

## Gaps

- A scroll container that gets a scrollbar from its content lays out its content in full.
- The first read after a full cascade lays out the page in full.
- Table cells, floats and inline-blocks are not reused on their own.

Not tested: wall time, Windows.
