# Colors out of sRGB, Oklab gradients and open round borders as in Chrome

2026-12-28

A color such as `oklch(62.3% .214 259.8)` is out of sRGB. Bare cut it to bytes when it read the style. Chrome keeps the exact numbers until it paints. Bare now does the same. Tailwind and shadcn use such colors for almost all of their pages.

## Changes

- `bare_css::wide`: a color out of sRGB, or with an alpha that is not a whole byte, is a key into a table. `Color` stays 4 bytes. A page with no such color
  only reads one flag for each list of items. `getComputedStyle`, the canvas API and style blocks get the plain color.
- `bare_paint::wide`: solid colors are clamped and mixed in whole numbers. See-through ones are mixed in floats. Skia does the same.
- `bare_paint::oklab`: gradients in Oklab and Oklch mix in that space, and each pixel is converted. Before, short sRGB pieces stood in for the curve.
- `rgb(r g b / a)` keeps its alpha. `rgba(r, g, b, a)` rounds it to a byte.
- A round solid border with a side that is not there paints each shared corner once. Before, both sides painted it.
- An inline box with `opacity` and nothing else to paint fades its text. Before, the opacity had no effect.
- `letter-spacing` and `word-spacing` are cut to 1/65536 px. The kerning of a variable font has steps of 1/64 unit.
- `shape-rendering: crispEdges` turns off soft edges for upright filled rectangles.

## Result

Pixels that differ from Chrome 159, at 1280x900:

| Page | Before | After |
| --- | --- | --- |
| ui.shadcn.com | 9,386 | 117 |
| tailwindcss.com | 4,462 | 172 |
| vuejs.org | 530 | 2 |
| 20 round borders with an open side | 1,767 | 16 |

The 15 exact pages stay exact. The first capture of vuejs.org was bad, and a second one was normal. The number for "Before" of vuejs.org can include an ad that loaded late.

## Cost

`cost_matrix.sh`, 202 rows of `bare-stress`, `style_load`, `cssom_load` and `sheets_load`, base 22b4df145: no row over +0.5%. The change of `opacity` came after that run. It moves one check in `inline_box`.

One repaint with a screenshot, 20 frames, smallest of 3 runs: +2.6 to +4 million instructions on each small page, which is +4% to +25%. `perf` puts it in the loop of `png::write_file` on two of the three pages that I profiled. This branch does not change that loop. The compiler built it in another way. Without the PNG a small page takes 1.84 million instructions for a frame, and 1.99 million before.

## Not done

- `oklch(from ...)` with a flat gradient can be 1 level off.
- Gradients in lab, lch, hsl and hwb still use short pieces.
- `crispEdges` has no effect on paths and circles.
- Animations and faded layers of a color out of sRGB use the plain color.
