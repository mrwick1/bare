# Inline boxes on more than one line

2026-12-27

An inline box with a background, a border or round corners can break over lines, for example `<code>` in a paragraph. Chrome cuts such a box at the ends of the lines (`box-decoration-break: slice`): only the first piece has a left edge and only the last has a right one. Bare drew each piece as a box of its own, with four round corners and four sides.

Now paint gives each piece a style without the edges that are cut (`ComputedStyle::sliced`). Pictures, gradients and shadows are placed as if the pieces were in one row, and each piece shows its part. The code runs only for an inline box with a border, round corners or a rare property.

A round border that has no line on one side also changed: the background now ends under the middle of the border, as in Chrome.

## Measurements

Pixels that differ from Chrome 159:

| Page | Before | After |
| --- | ---: | ---: |
| doc.rust-lang.org/book | 20 | 8 |
| lab `halfr` (90 boxes with round corners on some sides) | 974 | 171 |

Instructions for each frame against main after #1563 (the change before this one, #1564, is part of the difference; 3 runs, the smallest):

| Page | Before | After |
| --- | ---: | ---: |
| lab `posmany` | 140.24 M | 136.70 M (-2.5%) |
| lab `icons` | 269.70 M | 267.48 M (-0.8%) |
| lab `taginl` (220 tags) | 46.75 M | 43.14 M (-7.7%) |

Cost rows `bare-stress run` (180 rows): three are over the rule. `inline-pre-lines` 20000 (+1.07%, +0.92%) and 200000 (+1.24%, +1.21%) come from #1564 and are in its file. `floats-one-tall` 200000 (+0.56%, +0.53%) is new in the list. Hypothesis: it also comes from #1564, because this change does not touch layout.

## What is left

- An outline around such a box is one line around all pieces in Chrome. Bare draws one outline for each piece.
- `box-decoration-break: clone` is not supported.
- Where two sides of a round border meet next to a side with no line, one or two pixels for each corner differ.
