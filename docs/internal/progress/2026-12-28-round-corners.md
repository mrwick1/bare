# Round corners, border sides and small surfaces as in Chrome

2026-12-28

Seven of the 30 test pages now have the same pixels as Chrome. Main had two or three. The rest of the near-zero pages differed at corners.

## Changes

- A corner is worked out with the numbers of its raster tile. A corner that the edge of a tile cuts is drawn once for each tile, as Skia does.
- A border with different sides and round corners has soft clips for the ring and for the two diagonals, multiplied in Chrome's order
  (`Item::Side`, `Canvas::fill_side`). The sides are drawn top, bottom, right, left. A side with a square inner corner is one flat shape.
- `inset`, `outset`, `groove` and `ridge` change their tone on the diagonal. Before, the last side had the whole corner. The outer band of a round
  `groove` is the smaller half. A `groove` of 1 px is a plain line.
- The background of an inline box covers an earlier letter that reaches into it.
- A scroller that shows what is behind it is a surface of its own (up to 2^19 pixels). A scrollbar thumb is drawn from a small picture that is stretched.
- A blurred shape is not cut at raster tiles.
- A form control loses the native look when the page sets a border or a background, also with the value that it had (`ComputedStyle::is_restyled`).

## Result

Pixels that differ from Chrome 159:

| Page | Before | After |
| --- | --- | --- |
| news.ycombinator.com | 2 | 0 |
| docs.python.org, re | 4 | 0 |
| getbootstrap.com, album | 6 | 0 |
| The Rust book | 8 | 0 |
| lobste.rs | 11 | 0 |
| rust-lang.org | 12 | 2 |
| kernel.org | 40 | 24 |
| nodejs.org | 1,541 | 1,161 |
| 120 boxes with three border colors | 756 | 14 |
| Form controls with a style of the page | 2,553 | 22 |

motherfuckingwebsite.com and danluu.com stay at 0. No page gets worse.

## Cost

`cost_matrix.sh`, the 188 rows of `bare-stress run` and `style_load`: mean change +0.001%, no row over +0.5%.

Instructions for one repaint, 20 frames, base e50f06eef: kernel.org -53%, go.dev -8%, react.dev +2.9%, the Rust book +6.3% (3.2 million). The profile
shows it in `Canvas::restore`: one more surface is put on the page. Hypothesis: it is the see-through side bar. Other pages are inside the noise of the measurement (5%).

## Not done

- A side polygon is not cut at a raster tile (14 pixels in the test above).
- The diagonal is up to 15 levels off when the other corner of the side has one color. The cause is not known.
- An inner radius of 1 px gives one pixel in each corner that is 4 to 6 levels off.
- Borders with translucent sides are drawn with no layer.
