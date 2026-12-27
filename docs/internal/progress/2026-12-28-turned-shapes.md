# Turned boxes, border corners and small shadows with the pixels of Chrome

2026-12-28

Shapes in a turned or scaled box, the corners of borders, and small round clips now have the pixels of Chrome. The nine exact pages stay exact. No page
gets worse.

## Changes

- A box under a flat matrix is no longer drawn as a bitmap first, when it holds only shapes. The outlines go through the matrix and are filled once
  (`direct.rs`). A box with text or a picture still uses the bitmap.
- A square border draws its sides in the order of Chrome. The later side covers the corner. Only a side next to a finished one of another color has a miter,
  and the miter has soft edges (`solid_sides` in `frames.rs`).
- A shadow with no blur is cut 1 px inside a round box with an opaque background, as a blurred one was.
- A round clip is made as a clip, also when it is small: Skia drops its faintest pixels (`Onto::Clip` in `restore_outside`).

## Result

Pixels that differ from Chrome 159:

| Page | Before | After |
| --- | --- | --- |
| github.com, torvalds/linux | 257 | 50 |
| Wikipedia, CSS | 189 | 79 |
| pypi.org | 72 | 57 |
| turned and flipped icons | 345 | 0 |
| triangles and borders with mixed colors | 1,129 | 0 |
| turned and scaled boxes | 13,091 | 482 |
| turned and scaled SVG shapes | 14,012 | 1,113 |

The hash of the `borders` fixture changed. That page had 9 other pixels than Chrome, and has none now.

## Cost

`cost_matrix.sh`, the 188 rows of `bare-stress run` and `style_load`: no row over +0.5%. None of them paints.

Instructions for one repaint, 20 frames, smallest of 3 runs, base 395d32474: Wikipedia -25.6%, pypi.org -25.0%, github.com -3.8%, react.dev +3.7%. Test pages:
turned SVG shapes -15.7%, triangles -10.9%, turned boxes -3.1%, turned icons +0.1%, buttons and avatars +2.6%. Public pages change by about 5% between two
runs, and Wikipedia and pypi.org by about 10%.

## Not done

- A box with round corners at 45 degrees has edge pixels that are up to 17 levels off.
- A line that a matrix makes exactly 1 px wide can be a hairline in one browser and not in the other.
- Text and pictures in a turned box are still a bitmap.
- A picture with a round clip at half a pixel has other edge pixels, and a small picture can be 1 level off.
