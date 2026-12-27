# The blur of Chrome in lanes: 4 rows at a time

Follows [the blur with the bytes of Chrome](../../../crates/paint/src/blur.rs) (#1522). It replaces the idea of #1503 (a 4x faster blur of the old code), which no longer fits.

## Problem

`blur.rs` blurs one row at a time. For each pixel it tests the edge mode (`Mirror` takes a `rem_euclid` of the place), indexes the row with a bounds check, and does 4 channels with `u64` multiplications. A full-window `backdrop-filter` of 4 px costs 446 M instructions. 92% of them are in `Sums::pass`.

## Design

- The blur takes `LANES = 4` rows at a time. A sum is `[[u32; 4]; 4]`: 4 channels of 4 rows. The 12 sums of a band are 12 of the 16 SSE2 registers. Output pixels of a band are 4 pixels next to each other in the turned picture (`to[x * h + y0..][..4]`), so each store is one 16-byte store.
- A row is cut in the part before the pixels (`Mirror` only), the pixels and the part after them. The pixels have no test of the edge and no `rem_euclid`. A band whose rows are all clear is skipped, as a clear row was before. The last band takes clear rows for the lanes that it lacks.
- The same numbers as before: wrapping `u32` sums, the same buffers, the same `part` (now `u32`: it is below `2^32 / 12`, so a 32-bit by 32-bit product is one `pmuludq` for two lanes).
- `unsafe`: none. New dependency: none.

### What the compiler does (found by reading the assembly)

- With the step of the sums in the same body as the loops around it, LLVM kept every lane as a scalar (0 vector instructions in the loop, 6,000 instructions). The step is a function of its own (`#[inline(never)]`): there it makes vectors, and the state stays in memory between calls. A step costs 230 instructions for 4 pixels.
- For two sums (window over 254, deviation over about 135 px), a step of its own with `THREE = false` was scalar again. The step tests `THREE || !third.is_empty()`: the compiler cannot fold it, and then it makes vectors. This is a fact of this compiler (rustc 1.101), not a design: if a later version changes it, the two-sum case gets slower, not wrong. The test of the bytes finds a wrong result, not a slow one.

### Rejected

- 8 rows per band: 24 registers of sums, so spills; measured 325 M for the 446 M row (1.4x), against 141 M for 4 rows.
- `std::simd` or `core::arch`: nightly, or `unsafe` and one version for each architecture. Not needed for 3x.
- One sweep for each channel with a plane scratch: more passes over the row for a gain of about 10% (estimate, not built).

## Numbers

Machine: this PC (Linux 7.3), 3 runs for each cell, `perf stat -e instructions:u`, release with symbols. The spread is under 0.02% for every cell. "Page" is the whole `bare --paint` of the page. "Blur part" is the page minus the same page without the effect (or `bd_none`).

Old main = 36c58101 (before the blur of Chrome), from the numbers of #1503. Main = 466fbae66. New = this branch.

| Page | Old main 36c58101 (page) | Main (page) | New (page) | Blur part main → new |
|---|---|---|---|---|
| `bd_none` (no blur) | 43.18 M | 38.05 M | 39.07 M | none |
| `bd_4` full window 4 px | 557.8 M | 483.9 M | 180.5 M | 446 M → 141 M (**3.2x**) |
| `bd_10` full window 10 px | — | — | 184.9 M | — |
| `bd_20` full window 20 px | 562.3 M | 518.6 M | 192.9 M | 481 M → 154 M (**3.1x**) |
| `bd_60` full window 60 px | — | 605.2 M | 223.7 M | 567 M → 185 M (**3.1x**) |
| `bd_300` full window 300 px (two sums) | — | 878.3 M | 539.5 M | 840 M → 500 M (1.7x) |
| `blur400` `filter: blur(8px)` 400x300 | 149.5 M | 128.9 M | 86.8 M | 80.7 M → 38.5 M (2.1x) |
| `shadow` `drop-shadow` 400x300 | 158.3 M | 119.0 M | 74.8 M | 86.0 M → 41.8 M (2.1x) |
| `mixed` (all three, one page) | — | 235.7 M | 118.0 M | 201 M → 83.5 M (2.4x) |
| `button` 60 `drop-shadow(0 2px 4px)` of 40x20 | — | 166.7 M | 113.7 M | 131 M → 78 M (1.7x) |
| `plain` (no blur) | 49.0 M | 47.75 M | 48.81 M | none |

Numbers of #1503 (its own base, so not the same pages as above): `bd_4` 151.2 M, `bd_20` 152.5 M, `blur400` 71.6 M, `shadow` 74.8 M. Its lanes were 8 rows of 16 bits and did not give the bytes of Chrome. The new blur costs more per pixel (three sums of 32 bits), so 3x here is not the 4.8x of #1503.

The no-blur pages (`bd_none`, `plain`) show +1.0 M (+2%) with this branch. It is the same on every run. The profile shows the PNG writer split in other functions (inlining in another codegen unit), not the blur. Hypothesis, not checked in the assembly. It makes the gains above about 1 M smaller than they are.

Wall time (median of 3, CPU ms, not quiet: other builds ran): `bd_4` 63 ms on main, 22 to 39 ms new (the two runs of the new build differ because other builds ran). Under `CPUQuota=25%` (5 runs, sorted, other builds ran): `bd_4` main 137 182 188 205 239 ms, new 84 117 161 166 172 ms; `button` main 73 89 106 147 193 ms, new 66 68 74 128 189 ms.

Peak RSS (`/usr/bin/time`): `bd_4` 23.7 MB main, 23.7 MB new; `bd_300` 23.9 MB both. `held` is 4 times bigger per band (`ends[2] * 64` bytes, at most 4104 * 2 * 64 = 525 KB), the same for each row as before.

## Profile of main (`bd_4`)

`Sums::pass` 91.5%, `png::write_file` 3.5%, the rest under 1% each. After: `Run::step` 71%, `pass` 8%, `write_file` 10%.

## Tests

`crates/paint/src/blur_lanes_tests.rs` keeps the old `blur` as `old_blur` and compares the bytes, for `Clear` and `Mirror`:

- every kind of picture (noise, extremes, opaque, clear with spots, one color, stripes, clear rows between noisy ones, one pixel), sizes 1x1 to 64x3 and 3x64, odd sizes, 14 deviations from 0 to 20000;
- the windows 1 to 7, 100, 253 to 257, 300, 380 to 383, 1000 and 2736 to 2738 (the limit of 4104), with the deviation a little below, at and a little above;
- 300 random sizes and deviations, pictures of 301x257, 256x256, 255x9, 1000x33;
- an empty map;
- `Canvas::blur` of 80 random boxes that start or end outside the canvas, against the old blur of the pixels inside.

All 8 tests of the blur module pass (the 2 old ones and 6 new ones, release). The 6 new ones also pass with the old code in the place of `blur`, as they compare the old code with itself (not run that way). The PNG files of 11 pages (the 10 above with a blur or none, and `bd_300`, `bd_60`, `bd_10`) are equal byte for byte to the files of a build of main.

## Not tested

- Other architectures than x86-64 (the code is portable; its speed on aarch64 is unknown, the compiler may vectorize differently).
- The whole `bare-paint` suite (only the tests of the blur and `--test backdrop`, in a debug build, passed).
- A quiet machine for wall time.
- A window over 4104 pixels of two sums on real pages with a huge canvas.
- The cost rows of `cost_matrix.sh` (this is a `paint` change; no Vex row is touched).

## Noticed, not changed

- `box-shadow` has its own code (`shadow.rs`) and does not use `blur.rs`; no change there.
- For a deviation over about 135 px most of the time goes to the parts before and after the pixels (up to 4,103 places on each side). A shorter walk (a closed form for a constant edge) would help `bd_300`. It is a design change, not a part of this one.
- The `Mirror` head and tail still take one `rem_euclid` for each place.

## Measured again on main 56ec7bdfd

Whole page, 3 runs, spread under 0.01%. `bd_4` 507.0 → 182.2 M, `bd_20` 543.6 → 194.4 M, `bd_60` 634.9 → 225.0 M, `bd_300` 913.8 → 539.4 M, `blur400` 131.6 → 89.0 M, `shadow` 121.9 → 77.2 M, `mixed` 242.3 → 120.2 M, `button` 169.5 → 115.8 M. The PNG files of all 16 pages are equal.

Pages with no blur cost 1.5 M more (`plain` 49.73 → 51.26 M). Callgrind puts all of it in `png::write_file`, which this change does not touch. With `codegen-units=1` the difference is 0.0% (48.30 M both), so it is inside the cost rule.

All tests of `bare-paint` pass.
