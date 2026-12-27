# Focus rings, underline gaps and the scrollbar thumb as in Chrome

2026-12-27. Branch `feat/focus-ring`, base `a3ddcf8d8`.

## What changed

- An element that has the focus from the keyboard gets the ring of Chrome. `outline: auto` draws it: 2 px, round corners in the middle of the line for a square box, and the own radius for a round box. A dark page gets the light ring.
- A scroller with a bar and nothing focusable in it can take the focus.
- An underline and an overline are drawn under the letters, a line-through over them. Each one gets the shadow of the text.
- The gap that an underline leaves at a letter uses the exact thickness of the line and the exact baseline. Before, both were rounded.
- The thumb of a scrollbar counts whole pixels of the page. Before, a page of 1114.8 px gave a thumb that was 1 px too long.

## Pixels

`crates/paint/tests/{focus_ring,underline_order,underline_gap,scrollbar_thumb}.rs` hold the values of Chrome 159. With the fonts of the machine, motherfuckingwebsite.com is the same as Chrome in every pixel (24 pixels differed before). danluu.com differs in 7 pixels by 1 of 255 (57 pixels before, by up to 255).

## Cost

Instructions against an older main (`9a6093884` and its base), 106 rows of style, scroll, geometry, browser and `bare-stress`. Mean change: glibc +0.13%, jemalloc +0.31%. No row is over +0.5% under both allocators. Eight rows are over under glibc only, at most +0.71% (`inline-deep-spans-many-lines 100`). The base is older than this branch, so these numbers also hold the changes between the two.

## Gaps

- The wavy line starts up to 1 px from the place in Chrome.
- The generic `sans-serif` falls back to a serif face when the machine has no Arial.

Not tested: wall time, Windows, high-DPI rings.
