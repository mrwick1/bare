# Paint quarter turns and flips (2026-12-02)

Beta ticket OFS-52, part 3, step 2 of 3. Design: `../design-paint-transforms.md` (design C). Before this PR, layout moved a transformed box by the move part of its matrix and paint drew no turn. A box with `rotate(90deg)` showed upright. This PR draws exact quarter turns and flips (`rotate(90deg)`, `rotate(180deg)`, `rotate(270deg)`, `scaleX(-1)`, `scaleY(-1)` and products of them). Other matrices keep the old behavior until the next PR.

## What changed

- `css/src/transform.rs`: `is_turn`, `at` (the matrix about the origin, in page pixels), `apply`, `invert`, `bounds`, `origin`.
- `layout`: a box with a turn gets no move. The layout records `Layout::turns` (node, fragment, matrix), sorted by node.
- `paint/display.rs`: a turned box is a stacking context. `Item::PushTransform` and `Item::PopTransform` wrap its items. `extents` uses the bounding box of the turned box.
- `paint/lib.rs`: `turned` draws the body into a scratch bitmap and writes it back through the matrix. The canvas has no alpha. So the bitmap starts as the backdrop pulled through the matrix, the body draws over it as usual, and each pixel goes to exactly one pixel. No resampling. The rows step by a constant and skip the test for each pixel when the row is inside the area.
- `paint/hit.rs`: a point goes through the inverse matrix when it enters a turned box.
- `bare/browser_scroll.rs`, `browser_rects.rs`: `getBoundingClientRect` and `getClientRects` return the bounding box of the turned corners, also for the children of a turned box. `offsetWidth` and `offsetHeight` stay as they were.

Windows: no platform code. Layout and paint are the same on Windows and Linux.

## Tests

- `paint/tests/transform_turns.rs` (13): pixels of 90, 180 and flips, `transform-origin`, text, two turns of 180 degrees, a clip, opacity, no bitmap for a plain move, skew and 45deg and `scale(2)` are not turns, hit testing, `extents`, a band build.
- `bare/src/browser_rects_turn_tests.rs` (4): the rects of a turned box and its child, `offsetWidth`, `getClientRects`, `elementFromPoint`.

## Cost rows

Machine: archMachine. Base: `f0a0ba67` (main when the branch started). New: this branch. glibc, minimum of 3 runs.

`bare-stress run` of `boxes`, `overflow`, `position`, `floats`, `text`: 74 rows, `tools/js/cost_matrix.sh -g`. No row is over +0.5%. Mean -0.025%. Highest: `boxes-display-none 20000` +0.171%, `boxes-display-none 200000` +0.160%. These rows have no transform.

Pages through `bare URL --paint=FILE` (`tools/js/instr.sh`, includes the PNG encode):

| page                                      | base        | new         | change |
| ----------------------------------------- | ----------- | ----------- | ------ |
| `plain` (600 cards, no transform)         | 145,224,420 | 145,448,775 | +0.15% |
| `flat100` (100 cards, no transform)       | 72,939,410  | 72,983,182  | +0.06% |
| `turned` (500 plain, 100 turned)          | 146,804,068 | 147,293,030 | +0.33% |
| `rot100` (100 cards, all `rotate(90deg)`) | 74,255,653  | 113,821,711 | +53%   |

The `rot100` row is the cost of the feature, not a row with no transform. About 1.2M pixels go through a scratch bitmap and back. Correction (2026-12-02, in the next PR): the first measurement of this row, 113,821,711 (+53%), came from a binary that I cannot show had the final loops. The row measured again on main after this PR is 90,925,628 (+22%). The new figure is the one to use. The other rows of the table were not measured again.

Not measured: peak RSS of `rot100`. The scratch bitmap is at most 4 Mi pixels (`MAX_TURN`); a bigger box is not drawn turned. A kept spare buffer is at most 256 Ki words.

## Gaps

- The translation of the matrix is rounded to whole pixels. A turn about a half pixel is off by up to one pixel.
- A fixed box inside a turned box is not contained by it.
- The scroll overflow of a turned child is not counted.
- The layer for `opacity` on a box with nested turns is approximate.
- A non-atomic inline box (a plain `span`) gets no transform, as in Chrome. A `span` needs `display: inline-block` or a flex or grid parent.
- Only quarter turns and flips are drawn. `scale(2)` and `rotate(45deg)` wait for the next PR.

## Not tested

Windows. Peak RSS. A page with a turned box inside a scrolling box that scrolls while the box is on screen (the scroll offset passes through `off`; one test only). Turned boxes in a print or in a canvas screenshot with a window scale other than 1.
