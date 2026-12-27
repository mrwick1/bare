# Smaller pictures and the "…" of `text-overflow`

2026-12-27

A picture that a page shows smaller than its file differed from Chrome in almost every pixel. A line cut by `text-overflow: ellipsis` differed when
it had a link or more than one style.

## Changes

- `images.rs` asks for `image/webp`. A server that picks the format by `Accept` now sends Bare the same kind of file as Chrome, except AVIF.
- A smaller picture is drawn as Skia does it: halve it to the level below the drawn size, then sample that level at its exact place. Bare drew it
  from a copy of the size of the box.
- A JPEG whose size is a whole number of blocks is decoded at 1/2, 1/4 or 1/8 of its size with the reduced transforms of libjpeg-turbo
  (`Decoder::halve`). `Pixels::file` takes the number of halvings, so the full picture is not decoded.
- The "…" is its own run with the font and the color of the block, and with no underline. The first letter of a line always stays. When no letter of
  a text fits, the "…" goes behind the text before it.

## Result

Pixels that differ from Chrome (1280x900):

| Page | Before | After |
| --- | --- | --- |
| en.wikipedia.org | 41,904 | 201 |
| github.com/torvalds/linux | 7,103 | 309 |
| Test page for "…", without the right-to-left row | 470 | 0 |

The first GitHub number already has the WebP request and the new sampling. No other page of the 30 gets worse. crates.io, stripe.com and developer.mozilla.org
move or show other ads on each load.

The JPEG tests compare six files at three scales with the output of `djpeg -scale` from libjpeg-turbo.

## Cost

`cost_matrix.sh -g 'bare-stress run|style_load'`, 188 rows, base decb3e43a: mean -0.000% with glibc, no row over the rule. jemalloc runs only for a row
that is over with glibc. No row covers painting.

Instructions for one full repaint, 1280x800, mean of 20 repaints, best of 3 runs. Two runs of the same build differ by up to 5%; Wikipedia differs more.

| Page | main | This change |
| --- | --- | --- |
| en.wikipedia.org | 192 M | 156 M |
| react.dev | 313 M | 340 M |
| vuejs.org | 44 M | 42 M |
| github.com/torvalds/linux | 550 M | 565 M |

react.dev costs more: main copied a kept picture of the size of the box, and now each repaint samples the halved picture at its place. `Axis::row` mixes
the two rows of the picture once for each source pixel, which took about half of that extra cost away.

## Not done

- The "…" of a right-to-left line is still at the right end.
- AVIF.
- A kept copy of the sampled picture for a repaint at the same place.
