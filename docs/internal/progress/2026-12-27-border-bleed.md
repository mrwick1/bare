# The background under a border with round corners, as in Chrome

2026-12-27. Branch `fix/border-bleed`, base `e64f382ed`.

## What changed

- When all four borders are opaque and the corners are round, the background ends under the middle of the border. Before, both had the same outer edge, and the color of the background showed as a fringe at the corners.
- When a border lets the background through, the two are drawn in one layer, and the outer edge cuts the layer once.
- A round clip keeps only the pixels of its corner boxes, not the pixels of the whole box.

## Pixels

`crates/paint/tests/border_edge.rs` holds the values of Chrome 159. On the album page of Bootstrap, 505 pixels differ from Chrome, 549 before.

## Cost

Instructions against main at `9a6093884`, 54 rows of style, scroll, geometry, browser and `bare-stress`. Mean change: glibc +0.02%, jemalloc 0.00%. No row is over the rule.

## Gaps

- Borders that are dashed, that have more than one color, or that are not on all sides keep the old edge.

Not tested: wall time, Windows.
