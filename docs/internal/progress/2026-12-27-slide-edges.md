# A move by a part of a pixel gives soft edges

2026-12-27. Branch `feat/slide-edges`, base `803dee026`.

## What changed

- A `transform` or a `translate` that moves a box by a part of a pixel now moves its edges by that part. Before, the box went to the next whole pixel.
- Chrome puts the box on whole pixels in its own space first and moves the result. We do the same for backgrounds, borders, round corners, pictures, gradients, underlines, SVG shapes and clips.
- Text moves in quarters of a pixel in x and by whole pixels in y. A blurred shadow does not move by the part.
- The move itself is not cut to 1/64 px any more.

## Pixels

`crates/paint/tests/slide_edges.rs` holds the values of Chrome 159. In the lab page with 60 moved boxes, the pixels that differ from Chrome went from 1.93% to 1.61%, and most edges have the exact value.

## Cost

Instructions against main at `9a6093884`, 54 rows of style, scroll, geometry, browser and `bare-stress`. Mean change: glibc +0.02%, jemalloc 0.00%. No row is over the rule.

## Gaps

- Repeated background tiles, circles and `clip-path` go to whole pixels.
- An `overflow` clip can be off by 10 of 255 at its edge.
- The dither of a gradient does not move with the box.

Not tested: wall time, Windows.
