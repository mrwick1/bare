# SVG shapes and strokes with the curves of Chrome

2026-12-27. Branch `feat/svg-curves`, base `7cd6d57b` and PR #1487.

## What changed

- A curve of a path is filled as a curve, with exact coverage for each pixel. Before, it was cut into lines and sampled.
- A stroke is made as Skia makes it: offset quadratic curves, round joins and caps from conics, and miter limits.
- A line and a path thinner than one pixel are drawn as Skia draws a hairline.

## Pixels

`crates/paint/tests/svg_curves.rs` compares 5 pictures with the pixels of Chrome 159. In the SVG fixture, 0.02% of the pixels differ from Chrome, and none clearly (more than 32 of 255).

## Cost

Instructions with callgrind against `7cd6d57b`, which is also before #1487. One run for each row: callgrind gives the same count each time. No row is over the rule.

| `bare-paint` example `load` | glibc | jemalloc |
| --- | --- | --- |
| `dense 50` | +0.18% | +0.16% |
| `lines 1000` | +0.18% | +0.19% |
| `mixed 1000` | +0.20% | +0.20% |
| `controls 200` | -1.16% | -1.11% |
| `boxes 1000` | +0.11% | +0.10% |

The rows `browser_load svg` and `svgparse` (3 runs each, the minimum) moved by -0.04% to 0.00%.

## Gaps

- A dashed curve is still cut into lines.
- A curve that the edge of the picture or of a tile cuts differs by up to 48 of 255 on a few pixels. Skia cuts the curve there, and we do not.

Not tested: wall time, Windows.
