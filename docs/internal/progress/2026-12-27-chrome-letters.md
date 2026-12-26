# Letters have the pixels of Chrome

Goal: about 30 real pages with the same pixels as Chrome. The letters come first: each page has them.

## Reference

Chrome 159 headless with `--disable-lcd-text` and a fontconfig file with no hinting. Color smoothing and hinting are settings of the screen
of one PC, not of the page.

## What Chrome does

Read in the Skia sources, then checked against screenshots:

- FreeType gives the points in 1/64 pixel. An implied point is halfway between the rounded control points, cut to 1/64.
- Skia fills the outline with analytic edges: y goes to a quarter of a pixel, a curve is cut in 2^n lines, a coverage has 8 bits.
- A table then changes the coverage. It depends on how bright the text is (3 bits): contrast 0.2, gamma 76/64.
- A letter starts at one of 4 places in a pixel: `floor((x + 1/8) * 4)`.
- The blend multiplies the color and the background apart, and cuts each: `(c * a + c) / 256`.

## Design

- `analytic.rs` is a port of the Skia fill. It replaces `ab_glyph_rasterizer` for the built-in faces.
- `glyf.rs` reads which points are in the font file. `ab_glyph` does not tell them from the implied ones.
- The key of a mask has 3 more bits for the brightness. A page with text in two brightness classes keeps two masks for a letter.

## Result

- Test page with an "o" at 17 places in 6 colors: 0.59% other pixels before the last fixes, now 0.
- Lines of Noto Sans and Noto Serif Regular at 16 and 13 px: 0 other pixels.
- Still different: Noto Sans Bold, Noto Serif Bold and a few Mono signs. The built-in files are version 2.015 and 2.014. The installed ones are 2.004 and 2.006,
  with other outlines and widths.

Cost: instructions of `crates/paint/examples/load` (callgrind, one run per side, 6f6d6ac7 against this change, archMachine):

| Case | glibc | jemalloc |
|---|---|---|
| dense 50 | -1.65% | -1.61% |
| lines 1000 | -1.22% | -1.12% |
| mixed 1000 | +0.28% | +0.28% |
| controls 200 | +0.13% | +0.18% |
| boxes 1000 | +0.02% | 0.00% |

No row is over the rule. Wall time of the first paint of `dense 50`: 0.88 ms before, 0.99 ms after. The next paints: 0.62 ms and 0.52 ms (one run on
a machine in use). The peak memory of the first paint is about 0.3 MB higher in that run. The cause is not known.

## Not tested

- The cost matrix of the whole browser. Its rows draw no text.
- Arabic, Malayalam and symbol letters against Chrome.
