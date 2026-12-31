# Vertical text does not stop the reuse of flex and grid items

A layout after a change uses the results of the last one for each flex or grid item in which nothing changed. This was off for the whole page as soon as one element had vertical text (`writing-mode`). The compatibility table on each MDN page has vertical
headers. The main part of the page is a grid item, so each layout after its table arrived was a layout of the whole page: 318 M instructions for 20 changed nodes.

## Design

Only the boxes inside a box with another flow must be laid out again: their fragments are turned when that box is done. `Cx::turns` counts how many such boxes are around the one that is laid out. An item with no such box around it is kept, also when
it has vertical text inside: its fragments are the turned ones. The kept content widths (`kept_sizes`) follow the same rule.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Before: main 217b73ca8. Both sides were built on the Mac. M is a million instructions.

| | Before | After |
| --- | --- | --- |
| MDN, CSS `display`, load and picture, 4 runs | 8,802 to 9,210 M | 7,709 to 8,222 M (-10%) |
| `getBoundingClientRect` after a change on that page, 4 layouts | 642 M | 88 M |

The pictures are the same. Peak memory does not move. Pages with no vertical text do the same work as before.

92 cost rows (`grid-`, `flex-`, `table-`, `geometry_load`, `range_load`, `scroll_load`, `browser_load`): none is over the rule.

## Checks

- `keep_vertical_tests.rs`: 12 random pages with vertical, sideways and horizontal boxes in flex and grid containers, 150 random changes each. After each change the kept layout equals a new one. 150 more seeds pass too (`KEEP_SEEDS=150`).
  Without the check of `turns` the same test fails.
- A flex or grid item with a table with vertical headers is kept when the text next to it changes.
- The 20 `keep_` tests pass.
