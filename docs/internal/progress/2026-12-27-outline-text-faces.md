# The face of text that is drawn as outlines

2026-12-27

SVG text with a gradient, a turn, a skew or a stroke, and HTML text with `-webkit-text-stroke`, was drawn with the built-in Noto faces. Plain text on the same page used the web font or the installed font. The letters had the wrong shape and stood in places that belonged to another font.

These texts now take their outlines from the same faces as plain text, with the same shaping, kerning and letter spacing. They are exact curves, as other SVG shapes are, and not polygons. A slanted or bold face that Bare makes itself also works. Text inside a `clipPath` now has an outline too (not tested).

## Measurements

Lab page `svgfont` (10 texts, 1280x500, real fonts): 23,381 pixels differed from Chrome, 13,355 differ now. Clearly different: 2.92% before, 0.10% now.

Cost of one frame, instructions (`bare-drive`, 3 runs, the smallest):

| Page | Before | After |
| --- | ---: | ---: |
| `svgfont` | 202.57 M | 37.62 M |
| `icons` (1,500 icons, no text) | 269.7 M | 269.7 M |

## What is left

Chrome draws most of these letters as masks: it rounds the place of a letter to a quarter of a pixel and makes the edges stronger. Bare fills the outline at its exact place. So the soft edges still differ, mostly by less than 30 steps of 255.
