# Edge pixels: gradients, scaled pictures, dotted lines and raster tiles

2026-12-27

Four small causes of pixels that differ from Chrome on real pages, all in the painting code.

## Causes and changes

- **The end of a gradient.** Chrome keeps the length of a gradient background with a fraction. The last row and the last column then cover a part of a
  pixel. `layer::last` works out where they are, and `draw_gradient` gives them their coverage.
- **A scaled picture with alpha.** Skia makes the smaller size of a picture with alpha with 16 bits for the place between two pixels. It uses 4 bits
  for a picture with no alpha. `resize::stretch_clear` is a port of `bilerp_clamp_8888`.
- **`dotted` and `dashed` lines of text.** The line is as thick as a tenth of the text, with its fraction. Only the length of a dash comes from the
  thickness in whole pixels. `Builder::text_dashes` follows `DrawLineAsStroke`. A line above a text starts its own thickness higher, a line with
  `text-underline-position: under` starts 1 px lower, and the second line of a `double` one counts the fraction. An own
  `text-decoration-thickness` goes to whole pixels.
- **Raster tiles of a small surface.** Chrome draws a layer of up to 512 px in one tile. Bare always cut at 254 px, so the dither pattern of a
  gradient started again too early. `gradient::Nest` holds the distance of the tiles for each canvas.

`abbr[title]` now has its dotted underline (`ua.css`).

## Result

Pixels that differ from Chrome 159 at 1280x900:

| Page | Before | After |
| --- | --- | --- |
| www.postgresql.org | 2,271 | 20 |
| en.wikipedia.org | 734 | 324 |
| www.w3.org, CSS Grid | 212 | 169 |

COST

## Not done

- The last dot of a line of text can cover a part of a pixel in Chrome.
- A picture inside a small surface still uses the tiles of the page when it is scaled (`resize::Axis::drawn`).
