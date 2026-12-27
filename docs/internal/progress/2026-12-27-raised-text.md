# Raised text and the width of a text run

2026-12-27. Branch `fix/raised-text`, base `0e8d3d02b`.

## What changed

- **Raised text.** Chrome draws the text of a box with `vertical-align` a whole number of pixels from the box around it. Bare drew it at its part of a pixel, so the text was one pixel off on some lines. Now paint rounds the move of the nearest box (`inline::snap_raised`). `getBoundingClientRect` still gives the exact place, as in Chrome.
- **The width of a run.** Chrome rounds the width of a run up to 1/64 px. Bare let the first 1/100 of a step pass, so some runs were 1/64 px too narrow. All letters after such a run were at another quarter pixel. Now only the noise of an `f32` passes (`font::lu_up`).

## Pixels

A lab page has 12 kinds of `vertical-align`, each at 32 parts of a pixel. The raised text now has no pixel that differs from Chrome 159. The text next to it differs in 4 of the 12 kinds (see Gaps).

The text "989 points" on news.ycombinator.com is 2,756/64 px wide in Chrome. Bare gave 2,755/64 and now gives 2,756/64. The count of news.ycombinator.com stays about the same (567 of 1,152,000 pixels, 561 before): its other pixels have other causes.

## Cost

96 rows of layout, tables, text and paint: mean +0.03%. One row is over the rule under both allocators: `inline-pre-lines 200000`, +0.58% and +0.57%.

## Gaps

- When a raised box makes its line higher by a part of a pixel, Chrome rounds the place of the other text on that line too. Bare does not.
- `vertical-align: middle` on a box that has a raised box in it uses the metrics of both in Chrome.

Not tested: wall time, Windows.
