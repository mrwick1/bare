# Box shadows have the pixels of Chrome

2026-12-27. Branch `feat/box-shadows`.

## What changed

- `box-shadow` follows the blur of Skia (`crates/paint/src/shadow.rs`). Sigma is half of the blur radius. Offsets and spread keep their fractions.
- A square shadow with room for the blur on both sides uses the analytic curve of Skia. Other shadows blur a mask: a small Gaussian below sigma 2, and three box sums from sigma 2.
- A round shadow with a flat middle is made once at its smallest size and then stretched.
- A spread makes small radii grow by the rule of CSS Backgrounds 4.
- Under an opaque background with round corners, the shadow goes 1 px below the box, as in Chrome.
- `overflow: hidden` with round corners cuts with the same coverage as a round background.

## Check

Test pages with many shadows, 1280 px wide, against Chrome 159 with the same fonts. The number is the count of different pixels.

| Page | Before | After |
| --- | --- | --- |
| 36 square shadows with offsets at a part of a pixel | not counted | 0 |
| 60 square shadows, some on boxes at a part of a pixel | not counted | 0 |
| 68 outer and inset shadows, square and round | 7102 | 451 |
| 36 round fills, clips and shadows | 1540 | 274 |
| 50 small boxes with a radius of 7 px | 4572 | 820 |

`crates/paint/tests/box_shadow_bytes.rs` holds bytes of Chrome for 10 cases.

## Cost

Instructions of a release build, one open and one screenshot:

| Page | Before | After |
| --- | --- | --- |
| 60 round cards | 171.5 M | 127.0 M |
| 60 square boxes | 122.4 M | 106.9 M |
| One big box | 78.2 M | 63.9 M |

The rows `geometry_load`, `scroll_load` and `sticky_load` of the cost matrix change by +0.023% at most (7 rows, glibc). They have no shadows, so they show that other painting costs the same.

30 pages against Chrome with its real fonts: the part of the pixels that differ fell from 3.66% to 2.96%. This number includes the exact JPEG decoder of #1518. The part with a clear difference is 0.29%.

## Limits

- Chrome draws in tiles of 254 px, and the place of a round corner in its tile changes some edge pixels by up to 8 levels. Bare draws a corner in the same way at each place.
- The corner pixels of a round box with a shadow can differ by 1 level.
- `text-shadow` and `drop-shadow()` are not compared with Chrome yet.
