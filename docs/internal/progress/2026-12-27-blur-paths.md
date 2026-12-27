# Blur in bands, and an active edge list for long paths (2026-12-27)

Two changes in `crates/paint/src/canvas.rs`. Every pixel stays the same, byte for byte. Base: `2b0c4784`.

## Problem

- `Canvas::blur` cost about 500 instructions per pixel at any radius (`backdrop-filter: blur(4px)` over the window: 558 M instructions, the page without it: 43 M).
- `fill_poly_rule` looked at all edges of the polygon for each row. A chart of 20,000 points cost 711 M instructions.

## Cause

- Blur: `box3` did four divisions by a runtime width for each pixel in each of the six passes. The column pass copied one pixel at a time through a column buffer. A profile gave 70% of the time in `box3`.
- Paths: `edges.iter().filter(..)` for each row (`near`). Cost: edges times rows.

## Design

### Blur

- A band of 8 lines (rows or columns) is one unit. A sample of the band is four planes (one for each channel) of 8 lanes. A box is a running sum for each lane, so the compiler makes vector adds. The column pass reads 8 pixels of a row at a time: it walks memory in rows.
- The division by the width is a multiplication. The quotient is exactly the old one for every sum that can occur:
  - Width up to 255 (`h` below 128, sigma up to about 127): sums fit 16 bits (eight lanes in a vector). `x / width` is `(t + ((x - t) >> 1)) >> (l - 1)` with `t = x * m >> 16` (Granlund and Montgomery, figure 4.1). `pmulhuw` does the product.
  - Width up to 4095: 32-bit sums, `x * m >> 32` with `m = ceil(2^32 / width)`. Proof in the comment of `reciprocal`: `x * e < 256 * width * width < 2^32`.
  - Wider (sigma over about 1400): `s = 26 + ceil(log2 width)`, proof in the comment, a shift that is not a constant.
- The sum starts with the rounding half in it, so no add is needed for the rounding.
- Safe Rust, no new dependency, no threads. The compiler vectorizes for the baseline target (SSE2). Three small functions (`start_sums`, `slide`, `box3_small`) are `inline(never)` on purpose: inlined, LLVM turned the sums into 32 scalar registers and the update loop was scalar (measured: 274 M instead of 151 M).
- Rejected: AVX2 with `target_feature` (needs `unsafe` and a run-time check). Rejected: floating point division (not exact). Rejected: 16 lanes (the sums do not fit in the 16 vector registers).

### Paths

- A polygon with edges times rows above 65,536 sorts its edges into buckets by the row where they enter (a counting sort, so each bucket ascends by edge index). The active list `near` is kept in the order of `edges`: a merge of the old list and the new bucket, and a filter for the edges that end. The crossings of a row come in the same order as before, so winding and float sums are the same.
- A smaller polygon (a rectangle, a letter, an icon) uses the old filter. The buckets cost more than the filter for it: first try (limit 24 edges) made 200 SVG icons +2% slower. Limit now edges times rows (the cost of the old filter).
- An edge with a NaN end never crosses a row. It is not in a bucket.
- Rejected: a sort of all edges by top with an active list sorted again at each row (the sort cost +13% on the icons page). Rejected: a global edge table with a DDA step of x (a bigger change; it would also help the long-step walk, see below).

## Results

Machine: archMachine (AMD Ryzen 9 5900HX, 16 threads, rustc 1.101.0), release build with symbols and frame pointers. Count: `perf stat -e instructions:u bare --paint=o.png URL`, 3 runs for each cell. Spread under 0.01% for every row. Pages: `~/.cache/10wh/fix/blur-paths/p`. Window 800 x 600.

| page | before (M instr) | after (M instr) | ratio |
|---|---|---|---|
| bd_none (no blur) | 43.18 | 43.18 | 1.00 |
| bd_4 (full window backdrop blur 4 px) | 557.79 | 151.19 | 3.69 |
| bd_20 (blur 20 px) | 562.35 | 152.55 | 3.69 |
| blur400 (`filter: blur(8px)` on 400 x 300) | 149.46 | 71.63 | 2.09 |
| shadow (`filter: drop-shadow(0 4px 8px)`, 400 x 300) | 158.26 | 74.77 | 2.12 |
| chart_2500 | 119.21 | 60.23 | 1.98 |
| chart_5000 | 211.65 | 83.50 | 2.53 |
| chart_10000 | 385.15 | 128.59 | 3.00 |
| chart_20000 | 711.32 | 216.94 | 3.28 |
| walk20k (20,000 segments, 400 px steps) | 15,406.8 | 15,044.6 | 1.02 |
| icons200 (200 small SVG icons) | 201.28 | 201.48 | 1.00 (+0.1%) |
| plain (40 cards, no blur, no SVG) | 49.01 | 49.02 | 1.00 |

- The blur part alone (`bd_4` minus `bd_none`): 514.6 M to 108.0 M, 4.8x.
- The page of a small blur has a fixed part (page, PNG write: 43 M), so its ratio is lower.
- Peak RSS (one run): `bd_4` 15.2 MB to 15.5 MB; `chart_20000` 21.9 MB to 22.3 MB; `walk20k` 21.6 MB to 21.8 MB. The band buffers are 128 bytes (blur) times the longer side.
- Old device (CPUQuota=25%, wall time in ms, 3 runs sorted): `bd_4` 113 113 129 to 52 62 72; `chart_20000` 214 237 246 to 99 108 120; `icons200` 68 82 136 to 56 65 75 (noise).
- PNG of all 12 pages from old and new binary: identical (`cmp`).
- Huge input: the window is fixed in `--paint`, so the blur row is the full window. For paths `chart_20000` and `walk20k` are the huge rows. Slow network and dropped connection: not on this path.

### Why `walk20k` does not get faster

A segment of 400 px crosses most rows of the 600 px window, so about two thirds of the edges are active in each row. The cost is the 8 crossings for each active edge in each row, not the filter. The active list cannot help. A different design (edges sorted by x with a DDA step, or a coverage accumulator like `font-rs`) would be the next step. This was the hunter's case "15.3 G"; it stays as it was.

## Tests

New files `canvas_blur_tests.rs` and `canvas_poly_tests.rs`, each with the old function as the reference (all tests pass on the old code too, except the ones that call `reciprocal` and `small_reciprocal`):

- `small_sizes_and_all_kinds`, `random_sizes_and_boxes`, `a_big_picture`, `a_huge_sigma_is_cut`: blur against the old blur, byte for byte. Sizes 1x1, 1xN, Nx1, odd, radius 0 to bigger than the image (sigma 0 to 1e6 and `f32::MAX`), boxes that reach outside the canvas, six kinds of picture (noise, premultiplied extremes 0 and 255, opaque, transparent, one color, stripes). The sigmas include the limits of the three division paths (127, 128, 2047, 2100).
- `the_reciprocal_is_exact`: for each odd width from 3 to 2^17 + 1, each multiple of the width and the value before it up to 256 widths (these are the thresholds of the division), and every sum for each width up to 301. `the_small_reciprocal_is_exact`: every 16-bit sum for each odd width from 3 to 255.
- `simple_shapes`, `random_polygons` (4,000 polygons, both fill rules, self-crossing, horizontal edges, repeated points, NaN points and NaN `y`, coordinates outside the canvas on each side, huge, infinite and equal, random clips), `long_paths` (walks with short and long steps, a zig-zag with equal x), `polygons_around_the_bucket_limit` (edges times rows on both sides of the limit): polygon against the old polygon fill.

Run: `cargo test -p bare-paint --lib -- canvas_blur canvas_poly`: 10 passed (42 s in a debug build, most of it the reference fill on big polygons).

## Not tested

- `cargo check` of the other crates and `t` (the full tests that cover `canvas.rs`) are for `tools/ship.sh`.
- Cost gate rows (`cost_matrix.sh -g`): not run.
- Other CPUs: the vector code is for SSE2 (baseline). On aarch64 it should vectorize the same way. Not measured.
- A canvas of more than 2^24 rows: the bucket row of an edge (`floor(top)`) assumes `y + 1` is exact in `f32`. No real canvas is that high.
- Blur with `h` of 65,536 (the cut) on a big picture: only on small pictures.

## Callers that blur more than they need (not changed)

- `effect::apply` `Op::Shadow` copies and blurs the whole map (box plus the reach on four sides), also the rows and columns where the shadow is empty. A mostly transparent box (an icon with `drop-shadow`) pays for the whole map.
- `Item::Backdrop` and `effect::backdrop` blur the whole border box cut to the clip. For a box much bigger than the window this is the window. The edge pixels count as the pixel at the edge of the box, so the area cannot be smaller without a change of pixels.
- Hypothesis, to verify: `Op::Blur` blurs the whole map of the box, also the part outside the window.
