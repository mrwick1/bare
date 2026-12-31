# An absolute or fixed box that did not change is not laid out again

A read of a size after an edit lays out only what changed (`keep.rs`). But each box with `position: absolute` or `fixed` that has the window, or a changed block, around it was laid out again each time. An open menu, a side bar or a
dialog with a long list then cost its full layout for each edit next to it.

## Design

Such a box is its own formatting context, as a flex item is. So `block::absolute` now asks `Cx::lay_kept` (`keep_items.rs`), the same map that keeps flex and grid items. The key has the space, the width, the margins and the height
that the two sides give. The place of the box is found after it, so a box that only moves is kept too. A box that changed takes its clean blocks from the last layout.

Another design: keep the fragments of the box in the list of its containing block. It needs a second rule for the boxes of the window, and the map is there already.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs of each. Before: main 8dc1d3687. Both sides were built on the Mac. M is a million instructions.

| Page | Before (M) | After (M) |
| --- | --- | --- |
| 100 edits and reads next to a popup with 1,500 rows | 7,550 | 494 (15x) |
| theguardian.com | 7,014 to 7,743 | 6,781 to 7,200 |
| stripe.com | 14,096 to 14,388 | 13,470 to 14,061 |
| github.com, rust | 5,612 to 5,675 | 5,615 to 5,652 |
| developer.mozilla.org | 7,134 to 7,714 | 7,333 to 7,441 |

The live pages are the same within their spread, and so are their pictures, but for an animated part of stripe.com and the logos of vercel.com. That site sends two versions of its page, and main shows both too.

Cost rows of layout, render, scroll, frames, stylesheets and `bare-stress` (216 rows, both allocators where a row can go over): mean change +0.002%, no row over the rule.

## Checks

- `keep_absolute_tests.rs`: random changes to pages with absolute, fixed, sticky and relative boxes in flex, grid, columns and scroll boxes. The kept layout must be equal to a full one. 400 seeds passed by hand, and 16 run in the test.
- The same file counts the fragments that are kept. It fails without this change.
- All tests of `bare-layout` pass.
