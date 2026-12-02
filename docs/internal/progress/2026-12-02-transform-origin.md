# `transform-origin` (2026-12-02)

Beta ticket OFS-52, part 3, step 1 of 3. Design: `../design-paint-transforms.md` (owner approved 2026-12-02, recommendations taken). Bare had no `transform-origin`, so the matrix of a transform turned about the top left corner of the box. CSS turns about the middle. This PR adds the property and the matrix about the origin. Paint does not use the matrix yet. No page looks different.

## What changed

- `transform-origin` is a picture property with one slot (`Property::TransformOrigin`). Its value is the keyword `center` (the default) or a `Grid::Origin` in the side list of the grids, with the x and the y as a length or a percent. One or two places are read (`left`, `top`, `50% 0`, `10px bottom`), and a z offset is read and dropped. `calc()` is not good (a gap).
- One slot, not two (x and y). The declaration of a style owns its longhands as bits of a `u128` (`bare/src/browser_style_block.rs`), and `Property::COUNT` was 127. It is 128 now. The next new property needs a wider mask first.
- `getComputedStyle(el).transformOrigin` and `el.style.transformOrigin` work. The computed value is the specified places (`50% 50%`, `0px 0px`). Chrome gives the used pixels (`50px 25px`): a gap.
- `transform::about(m, ox, oy)` gives the matrix about a point. The next PR uses it.

## Tests

- `css/src/transform_origin_tests.rs` (6): words and lengths, values that are not good, `inherit`, the cascade (`em` as pixels, the default), `about` for a quarter turn and a scale.
- `bare/src/browser_computed_transform_origin_tests.rs` (2): the computed text, and a set from a script.

## Cost rows

Machine: archMachine. Base: `f0a0ba67` (main). New: base plus this PR. 58 rows, 3 runs each (minimum), glibc: `bare-stress run` of `boxes-*` and `text-*`, `style_load`, `cssom_load`, `preload_load style`. No row is over +0.5%, so jemalloc did not run. Mean +0.077%.

Highest: `cssom_load computed 10` +0.451%, `cssom_load computed 1` +0.442%, `style_load shorthand 10` +0.404%. The `bare-stress` rows stay under +0.19%.

Hypothesis: the `cssom_load` and `style_load` rows grow by one more accessor on the style object (`transform-origin`), about 1 in 250. Not measured apart.

## Not tested

Windows. The used-pixel value of `getComputedStyle`. `transform-origin` with `calc()`, with a z offset that is not 0, and with the edge offset form (`right 10px bottom 5px`).
