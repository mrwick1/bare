# Blur in bands of 8 lines (2026-12-27)

One change in `crates/paint/src/canvas.rs`. Every pixel stays the same, byte for byte. Base: main `36c58101`.

## Problem

`Canvas::blur` cost about 500 instructions per pixel at any radius. A page with `backdrop-filter: blur(4px)` over the window cost 554 M instructions. The same page without the blur cost 39 M.

## Cause

`box3` did four divisions by a runtime width for each pixel in each of the six passes. The column pass copied one pixel at a time through a column buffer. A profile gave 70% of the time in `box3`.

## Design

- A band of 8 lines (rows or columns) is one unit. A sample of the band is four planes (one for each channel) of 8 lanes. A box is a running sum for each lane, so the compiler makes vector adds. The column pass reads 8 pixels of a row at a time: it walks memory in rows.
- The division by the width is a multiplication. The quotient is exactly the old one for every sum that can occur:
  - Width up to 255 (`h` below 128, sigma up to about 127): sums fit 16 bits (eight lanes in a vector). `x / width` is `(t + ((x - t) >> 1)) >> (l - 1)` with `t = x * m >> 16` (Granlund and Montgomery, figure 4.1). `pmulhuw` does the product.
  - Width up to 4095: 32-bit sums, `x * m >> 32` with `m = ceil(2^32 / width)`. Proof in the comment of `reciprocal`: `x * e < 256 * width * width < 2^32`.
  - Wider (sigma over about 1400): `s = 26 + ceil(log2 width)`, proof in the comment, a shift that is not a constant.
- The sum starts with the rounding half in it, so no add is needed for the rounding.
- Safe Rust, no new dependency, no threads. The compiler vectorizes for the baseline target (SSE2). Three small functions (`start_sums`, `slide`, `box3_small`) are `inline(never)` on purpose: inlined, LLVM turned the sums into 32 scalar registers and the update loop was scalar (measured: 274 M instead of 151 M).
- Rejected: AVX2 with `target_feature` (needs `unsafe` and a run-time check). Rejected: floating point division (not exact). Rejected: 16 lanes (the sums do not fit in the 16 vector registers).

## Results

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release build with symbols and frame pointers. Count: `perf stat -e instructions:u bare --paint=o.png URL`, 3 runs for each cell. The runs agree to 0.1 M. Window 800 x 600.

| page | main (M instr) | this change (M instr) | ratio |
|---|---|---|---|
| no blur | 39.1 | 39.1 | 1.0 |
| `backdrop-filter: blur(4px)`, full window | 553.7 | 147.1 | 3.8 |
| `backdrop-filter: blur(20px)`, full window | 558.2 | 148.4 | 3.8 |
| `filter: blur(8px)`, 400 x 300 | 149.4 | 71.6 | 2.1 |
| `drop-shadow(0 4px 8px)`, 400 x 300 | 158.2 | 74.7 | 2.1 |
| mixed page (five blurs, SVG, text) | 1,804.6 | 773.8 | 2.3 |
| 200 SVG icons | 86.9 | 86.9 | 1.0 |
| 40 cards, no blur | 48.7 | 48.7 | 1.0 |

- The PNG files of 35 pages from both builds are identical (`cmp`): 10 pages for this change and 25 pages of the benchmark journeys.
- Old device (`CPUQuota=25%`, wall time, 3 runs, base `2b0c4784`): the 4 px blur went from 113-129 ms to 52-72 ms.
- Memory (one run, base `2b0c4784`): 15.2 MB to 15.5 MB. The band buffers are 128 bytes times the longer side.
- The counts are of a build that also had the rejected path change below. That change does not touch the blur.

## Rejected: an active edge list for long polygons

It made long SVG lines 2 to 3 times cheaper on `2b0c4784`. Main then got a new way to draw SVG curves (#1488), and the line charts no longer reach `fill_poly_rule`. On `36c58101`, the line charts of 2,500 and 20,000 points have equal counts. A gradient area of 20,000 points gains 1.2x (303 M to 250 M) and a `clip-path` of 20,000 points gains 1.1x. That is too small for the code it adds.

## Tests

New file `canvas_blur_tests.rs`. The old function is the reference.

- `small_sizes_and_all_kinds`, `random_sizes_and_boxes`, `a_big_picture`, `a_huge_sigma_is_cut`: the same bytes as the old blur. The cases have sizes from 1x1, radius 0 to more than the image, boxes that reach outside the canvas, and six kinds of picture.
- `the_reciprocal_is_exact`, `the_small_reciprocal_is_exact`: the multiplication gives the quotient of the division for the sums at each threshold.

## Not tested

- Cost gate rows (`cost_matrix.sh -g`): not run.
- Other CPUs. The compiler makes SSE2 vectors for the baseline target. aarch64 is not measured.

## Callers that blur more than they need (not changed)

- `effect::apply` `Op::Shadow` copies and blurs the whole map (box plus the reach on four sides), also the rows and columns where the shadow is empty. A mostly transparent box (an icon with `drop-shadow`) pays for the whole map.
- `Item::Backdrop` and `effect::backdrop` blur the whole border box cut to the clip. For a box much bigger than the window this is the window. The edge pixels count as the pixel at the edge of the box, so the area cannot be smaller without a change of pixels.
- Hypothesis, to verify: `Op::Blur` blurs the whole map of the box, also the part outside the window.
