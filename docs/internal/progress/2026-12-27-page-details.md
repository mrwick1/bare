# Details of real pages: picture sizes, border colors and table parts

2026-12-27. Branch `fix/page-details`, base `2252287f6`.

## What changed

- **Picture sizes.** The natural size of a picture keeps its fraction and its ratio. An SVG file with only a `viewBox` has a ratio and no size, so it fills its room.
- **Two-tone borders.** `inset`, `outset`, `groove` and `ridge` use the colors of Chrome. A very light color stays as it is on the light side. A border with no color of its own uses gray in a block box, and the text color in a table.
- **Default borders.** `fieldset` and `iframe` have the default border of Chrome. `frameborder=0` removes it. `bordercolor` works on a table and its cells. `hr noshade` is gray.
- **Frames.** The window of a frame is the content box of its `iframe`. A click in a frame adds the border and the padding. Before, both used the border box.
- **System colors.** The 44 names (`Canvas`, `ButtonText`, `GrayText` and so on) are in `crates/css/src/system.rs`. Before, a rule with such a name was dropped.
- **SVG.** An `svg` inside an `svg` has no CSS box. With `svg { display: block }` it was drawn twice. An `a` in an SVG holds shapes and gives them its `fill`.
- **Table cells.** The `min-width` and `max-width` of a cell count. The vertical offset of a cell is cut to 1/64 px.

## Pixels

Pixels that differ from Chrome 159, of 1,152,000.

| Page | Pixels |
|---|---:|
| kernel.org | 1,057 |
| news.ycombinator.com | 959 |
| w3.org css-grid-1 | 2,080 |
| postgresql.org | 2,488 |
| pypi.org | 5,076 |
| go.dev | 13,922 |

The new tests hold values of Chrome: `picture_sizes.rs`, `hr_and_cells.rs`, `relief_colors.rs`.

## Cost

144 rows of `cost_matrix.sh`, against `dd3c87c0b`, both allocators, instruction counts on archMachine. The mean is -0.336% with glibc.

Over the rule under both allocators:

| Row | glibc | mimalloc |
|---|---:|---:|
| `examples/style_load attrs 10` | +0.625% | +0.608% |

The first version of this row was +1.45%. The rest is the read of `bordercolor`, `frameborder` and `noshade`: hypothesis, not split further.

Three changes keep the cost down: the tree stores its root element once, an attribute is looked up in the list by its stored name, and a table of word lengths skips words that are no system color.

## Gaps

- The page in an `iframe` is not drawn. Only its box is.
- SVG `switch` is not drawn.
- Loose cells with no table around them get no anonymous table.

Not tested: wall time, Windows.
