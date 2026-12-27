# SVG `opacity` fades a group as one layer

2026-12-27. Branch `fix/svg-group-fade`.

## What changed

- `opacity` on a `<g>`, on a `<use>`, or on a shape with a fill and a stroke draws its content in one layer and fades the layer. Before, each shape got the opacity on its own, so shapes that overlap showed through.
- A shape with only a fill or only a stroke needs no layer. It keeps the alpha in its color.

## Pixels

`crates/paint/tests/svg_group_fade.rs` holds the values of Chrome 159. On go.dev, the pixels that differ from Chrome went from 1.36% to 0.95%, and those that differ clearly from 0.64% to 0.38%.

## Cost

Instructions against main at `9a6093884`, 14 rows. One row is over the rule: `style_load attrs 10`, +0.66% glibc, +0.71% jemalloc. This branch changes only `bare-paint`, and that row runs no paint code, so the growth comes from the commits on main between the base and this branch.

Not tested: wall time, Windows.
