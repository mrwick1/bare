# Outline points of letters, SVG pictures and round borders as in Chrome

2026-12-28

The points of an outline are now worked out with the same numbers, in the same order, as in Chrome. pypi.org, postgresql.org and rust-lang.org have no
pixel that differs from Chrome 159. That makes 12 exact pages of the 29 that both browsers show.

## Changes

- Letters: `skrifa`, which `harfrust` already has, scales the glyph in fixed point as Chrome does. The code for `glyf` tables in `bare-paint` is gone.
  This also covers the axes of variable fonts and CFF fonts.
- SVG pictures: the matrices are multiplied in 64 bits and cut to 32 bits once. The fit of the picture has the factor that Chrome adds when it rounds the
  box to whole pixels. Numbers in `transform` round as numbers of path data do (`bare_css::path::number`).
- Round borders: Skia makes the outline of a line at its place on the page, and not at 0 (`Round::placed`).
- A round shape over two raster tiles: Skia knows only the edges in its own tile, and that changes where it cuts a row (`halves` in `round.rs`).
- Skia counts the rows of a shape from its points. A curve can end a bit out of its box, and then the shape is one row or column bigger.
- A border of 1 px between two pixels draws each straight line before the corner that it goes to.
- A ring from `box-shadow: 0 0 0 1px` is drawn through a clip, also when a raster tile cuts its corner.
- A round clip is soft in each raster tile that has a row of a corner.
- The surface of a fixed box starts at the edge of its shadow on each side, and not at the largest of the four.

## Result

Pixels that differ from Chrome 159, at 1280x900:

| Page | Before | After |
| --- | --- | --- |
| pypi.org | 57 | 0 |
| postgresql.org | 20 | 0 |
| rust-lang.org | 2 | 0 |
| vuejs.org | 211 | 63 |
| github.com, torvalds/linux | 50 | 34 |
| react.dev | 12 | 10 |
| the two PyPI logos | 247 | 0 |
| 330 random round borders of 2 to 4 px | 419 | 7 |
| 330 random round borders of 1 px | 554 | 0 |

"Before" of the last two rows is a build of this branch with no change of the borders. No page gets worse. ui.shadcn.com, developer.mozilla.org and vuejs.org each had one bad capture, and a second one was normal.

14,892 glyph masks for each font against Skia: Alfa Slab 186 to 15 wrong pixels, Fira Sans 9 to 1, Inter 21 to 7.

## Cost

`cost_matrix.sh`, the 188 rows of `bare-stress run` and `style_load`: no row over +0.5%. None of them paints.

Instructions to open a page and draw it once, smallest of 5 runs, base 6526ec61f: a page with web fonts -26.5%, Inter -22.6%, the Rust book -5.8%, Hacker News
-2.9%. One repaint, 20 frames, smallest of 3 runs: 330 borders of 2 to 4 px +4.9%, 330 borders of 1 px +1.8%, 330 filled boxes +1.1%, a page of text 0.0%,
go.dev +2.2%, pypi.org -16.0%. Public pages change by 5% or more between two runs. The outline of each border is now made for each frame.

The program is 3 KB bigger.

## Not done

- A pill with an odd height has one more pixel at the right in Chrome, out of its box, with a coverage of 5 to 8 of 255.
- Borders with other widths on each side and round corners can be up to 5 levels off in a few pixels.
- No test covers the points of a variable font or the surface of a shadow: no file in the repository shows a difference.
