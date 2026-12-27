# SVG shapes with a gradient have the edges of Skia

2026-12-27. Branch `fix/svg-gradient`, base `69ff1eee4`.

## What changed

- **The edges.** A shape in one color got its soft edges from the analytic coverage of Skia (`analytic.rs`). A shape with a gradient still used the old sampler. Now both use the same coverage (`Canvas::curves` in `crates/paint/src/canvas.rs`), also for strokes of 1 pixel or more, rectangles and frames.
- **The colors.** Chrome mixes the colors of the stops of an SVG gradient before it multiplies them by their alpha. CSS gradients do this after. `Paint::of_svg` cuts each pair of stops with different alpha into 64 parts to get the same colors.

## Pixels

Pixels that differ from Chrome 159.

| Page | Before | After |
| --- | ---: | ---: |
| lab page of gradient shapes, without the text | 5,196 | 54 |
| debian.org | 11,315 | 8,787 |
| go.dev | 942 | 791 |

The new test `crates/paint/tests/svg_gradient_edges.rs` holds the values of Chrome.

## Cost

Instructions of one more frame that moves the whole page and its screenshot, against the build before the change: a lab page of 17 gradient shapes −2.5%, nodejs.org −5%, react.dev +1.5% to +4.9%. A live page varies by a few percent. A page with text only shows +2.8 million instructions, all in the loop of the PNG writer: the compiler gives another code for it in this build. So the drawing itself costs less than these numbers show. No row of `cost_matrix.sh` covers painting.

## Gaps

- `spreadMethod="reflect"` is not drawn.
- A stroke thinner than 1 pixel with a gradient uses the old sampler.
- Text with a gradient has the built-in face.

Not tested: wall time, Windows.
