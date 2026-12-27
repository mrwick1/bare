# A moved box keeps the fraction of its place

2026-12-27. Branch `fix/moved-remainder`, base `69ff1eee4`.

## What changed

A box at a part of a pixel with a `translate` of a part of a pixel was wrong by up to one pixel. An example is the "Download" button of debian.org: `top: 50%` with `translate(-50%, -50%)`. Its box was 72 pixels high in Bare and 71 in Chrome.

Chrome rounds the place of the box, moves it, and keeps the fraction for the box and all that is in it. Bare dropped this fraction. Now `whole_places` in `crates/paint/src/display.rs` removes only the fraction of the move. A box with paint containment still drops the fraction of its place, as in Chrome.

## Pixels

Pixels that differ from Chrome 159.

| Page | Before | After |
| --- | ---: | ---: |
| lab page, 96 moved, scaled and turned boxes | 46,054 | 30,204 |

In the lab page, square boxes that only move have no different pixel now. The rest is in scaled and turned boxes. On debian.org, the two areas of the button (1,762 pixels) have no difference now.

`crates/paint/tests/slide_remainder.rs` holds the values of Chrome.

## Cost

One more frame of the lab page: −0.1% instructions. debian.org: +5.3% and −11.0% in two runs, which is noise. The change is only in the code for a box that moves by a part of a pixel. No row of `cost_matrix.sh` covers painting.

## Gaps

- A box with `scale` or `rotate` is drawn as a bitmap, and the bitmap is then scaled. Chrome draws the text and shapes at the final size. Text in such a box is less sharp in Bare.

Not tested: wall time, Windows.
