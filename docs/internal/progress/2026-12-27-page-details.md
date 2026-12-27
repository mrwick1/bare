# Details of real pages: picture sizes, border colors and table parts

2026-12-27. Branch `fix/page-details`, base `56cee69d1`.

## What changed

- **Picture sizes.** The natural size of a picture keeps its fraction and its ratio. An SVG file with only a `viewBox` has a ratio and no size, so it fills its room.
- **Two-tone borders.** `inset`, `outset`, `groove` and `ridge` use the colors of Chrome. A very light color stays as it is on the light side. A border with no color of its own uses gray in a block box, and the text color in a table.
- **Default borders.** `fieldset` and `iframe` have the default border of Chrome. `frameborder=0` removes it. `bordercolor` works on a table and its cells. `hr noshade` is gray.
- **Frames.** The window of a frame is the content box of its `iframe`. A click in a frame adds the border and the padding. Before, both used the border box.
- **System colors.** The 44 names (`Canvas`, `ButtonText`, `GrayText` and so on) are in `crates/css/src/system.rs`. Before, a rule with such a name was dropped.
- **SVG.** An `svg` inside an `svg` has no CSS box. With `svg { display: block }` it was drawn twice. An `a` in an SVG holds shapes and gives them its `fill`.
- **Table cells.** The `min-width` and `max-width` of a cell count. The vertical offset of a cell is cut to 1/64 px.

## Pixels

Pixels that differ from Chrome 159, of 1,152,000. The branch has no part of PR #1538 yet.

| Page | Pixels |
|---|---:|
| kernel.org | 1,057 |
| news.ycombinator.com | 1,067 |
| w3.org css-grid-1 | 2,074 |
| postgresql.org | 2,524 |
| pypi.org | 5,346 |
| go.dev | 14,052 |

The new tests hold values of Chrome: `picture_sizes.rs`, `hr_and_cells.rs`, `relief_colors.rs`.

## Cost

COST

## Gaps

- The page in an `iframe` is not drawn. Only its box is.
- SVG `switch` is not drawn.
- Loose cells with no table around them get no anonymous table.

Not tested: wall time, Windows.
