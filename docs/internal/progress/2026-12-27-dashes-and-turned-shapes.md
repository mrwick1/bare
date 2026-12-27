# Dotted and dashed lines, round edges and turned shapes

2026-12-27. Branch `fix/dashed-lines`, base `dd3c87c0b`.

## What changed

- **Dotted and dashed borders.** Dots up to 3 px wide are squares on whole pixels, with the pattern of Chrome. Wider dots are round. A dash has the length, the gap and the partial pixels of Chrome.
- **Color on an edge.** Skia has more than one way to mix a color with the page. Bare now has these: a pixel of a slanted edge of a big shape, a pixel of a line of 1 px, a pixel of a picture with round corners, and a pixel of a gradient with round corners. A pixel that two parts of a shape touch gets two layers of color.
- **Which rule applies.** An edge pixel of a big shape uses the two-pixel rule. A shape that its clip or a raster tile cuts on the left or the right does not use it. A cut at the top or the bottom changes nothing. A see-through color has its own rule.
- **Round inline boxes.** The background of an inline box goes under all of its round border. Chrome makes it smaller only for a block box.
- **Turned shapes.** An ellipse with a `transform` has the numbers of Chrome. The answer to "is this outline convex" comes from the raster tile for a turned shape, and from the outline before the move for the others.
- **Letters.** A contour that starts with a control point, and a part of a letter with an offset (the dot of an `i`), are rounded as in Chrome.

## Pixels

Pixels that differ from Chrome 159, of 1,152,000.

| Page | Before | After |
| --- | ---: | ---: |
| doc.rust-lang.org/book | 87 | 20 |
| rust-lang.org | 125 | 27 |
| getbootstrap.com (album) | 334 | 100 |
| react.dev | 1,010 | 860 |

The new tests hold values of Chrome: `dashed_lines.rs`, `curve_blend_tests.rs`. Five older expected values in `paint.rs` changed. Each new value is closer to Chrome, or the same page has no other pixel.

## Cost

- Cost rows (`cost_matrix.sh`, 34 rows of layout, page and paint): mean −0.001%. No row is over the rule.
- No cost row covers the paint step. Instructions of the paint step on lab pages, old against new: boxes with round corners +0.2%, thin curves +2.4%, tags with round borders +2.8%, a filled path that is almost a circle +5.1%. This is a known cost: the new color rules need the two neighbor values of an edge.

## Gaps

- Dashes on a round border still differ at their ends.
- `opacity` on a picture is off by 1 level.
- A dotted or dashed line under text still differs.

Not tested: wall time, Windows.
