# Paint any matrix of a transform (2026-12-02)

Beta ticket OFS-52, part 3, step 3 of 3. Design: `../design-paint-transforms.md`. Before this PR, only quarter turns and flips were drawn. A box with `rotate(45deg)`, `scale(2)` or `skewX(20deg)` still painted upright. This PR draws any matrix that can be undone.

## What changed

- `css/src/transform.rs`: `warps(m)` is true when the 2 by 2 part is not the identity and `m` can be undone. `at` rounds the move to whole pixels only for a turn by a quarter or a flip.
- `layout/src/lib.rs`: a box with a matrix that `warps` goes into `Layout::turns`, as the quarter turns do. A matrix that cannot be undone (`scale(0)`) is a plain move, as before.
- `paint/src/smooth.rs` (new): the body of the box is drawn twice into bitmaps of its own, over white and over black. A pixel that the body covers in part is different in the two. The difference gives the alpha, and the pixel over black is the color times alpha. Then each pixel of the canvas inside the box takes the four pixels around the point that the inverse matrix gives (a bilinear sample, 8 bit weights) and goes over the canvas. A ring of clear pixels around the bitmap makes the edge smooth.
- `paint/src/lib.rs`: `turned` sends a matrix that is not a quarter turn or a flip to `smooth`.
- Hit testing, `extents`, `getBoundingClientRect`, `getClientRects`: no change. They already used the matrix and its inverse, for any matrix.

Windows: no platform code. Layout and paint are the same on Windows and Linux.

## Tests

- `paint/tests/transform_smooth.rs` (12): scale 2 and 0.5, 45 degrees, a smooth edge, a half clear box over white and over a red page (the alpha comes back), skew, a turn inside a turn, a clip, `scale(0)`, hit test, the matrix in the list.
- `bare/src/browser_rects_warp_tests.rs` (4): the bounding box of a scale and of 45 degrees, `elementFromPoint` on a corner of the turned box, `offsetWidth` and `offsetHeight`.
- `paint/tests/transform_turns.rs`: one test now says that a move, `scale(1)`, `rotate(0deg)` and `scale(0)` are not turns. Before it said that skew, 45 degrees and `scale(2)` were not.

Check with `bare-drive` on a release build: `rotate(45deg)`, `scale(1.5)` and `rotate(-20deg) scale(0.8, 1.2)` on three `inline-block` spans paint turned, scaled and skewed, with a smooth edge (screenshot read by eye, not diffed).

## Cost rows

Machine: archMachine. Base: `993c124f` (main with the quarter turns). New: this branch. glibc, minimum of 3 runs.

`bare-stress run` of `boxes`, `overflow`, `position`, `floats`, `text`: 74 rows, `tools/js/cost_matrix.sh -g`. No row is over +0.5%. Mean change 0.000%.

Pages through `bare URL --paint=FILE` (`tools/js/instr.sh`, includes the PNG encode):

| page | base | new | change |
| --- | --- | --- | --- |
| `plain` (600 cards, no transform) | 145,478,134 | 145,452,691 | -0.02% |
| `flat100` (100 cards, no transform) | 72,986,136 | 72,986,666 | +0.001% |
| `turned` (500 plain, 100 `rotate(90deg)`) | 147,318,622 | 147,294,064 | -0.02% |
| `rot100` (100 cards, `rotate(90deg)`) | 90,925,628 | 90,942,485 | +0.02% |
| `rot30-100` (100 cards, `rotate(30deg)`) | 74,313,175 | 200,609,171 | +170% |
| `scale100` (100 cards, `scale(1.5)`) | 74,246,783 | 277,631,169 | +274% |

The last two rows are the price of the feature. Each box is drawn twice, and each pixel of its bounds is sampled (about 60 instructions for a pixel at an edge or in text, about 25 for a flat pixel). The design said about 15 instructions for a pixel. That was a guess and is too low. A first version without the flat shortcut and with `floor` was 330,534,571 and 455,388,763.

Peak RSS (one run each): `rot100` 15,544 KiB (base 15,520), `rot30-100` 15,532 KiB (base 15,472), `scale100` 15,448 KiB (base 15,388), `flat100` 15,496 KiB (base 15,528). The boxes here are small. The bitmap of a box that fills the window is at most 4 Mi pixels (`MAX_TURN`), two of them for this PR, so 32 MiB in the worst case: not measured.

## Gaps

- The text of a turned box is sampled with the box, so it is soft at an angle. The design says so.
- Two paints of the box mean two runs of `Item::Backdrop` (a `backdrop-filter`) on white and on black. The blur of a box behind is then wrong inside a warped box. Not tested.
- A pixel that the body paints with a mode that is not "over" gets a wrong alpha. Not tested.
- The alpha is the mean of the three channel differences, so a color that is exactly the backdrop in one channel only is off by up to 1 in 255.
- The same gaps as the quarter turns: fixed boxes inside a warped box, scroll overflow of a warped child, `transform-origin` as used pixels.
- A matrix that cannot be undone is not hidden (Chrome paints nothing for `scale(0)`).

## Not tested

Windows. Peak RSS of a box as big as the window. A warped box inside a scrolling box while it scrolls. Printing and a window scale other than 1. A 3D matrix (`rotateX`, `perspective`): the matrix of those is not read as a 2D one today, so they stay as before.
