# Rotate and scale in paint

Date: 2026-12-02. Status: owner approved 2026-12-02, recommendations taken. Built in three PRs: `transform-origin`, quarter turns and flips (design C), then any angle and scale (bilinear). Ticket: OFS-52 (beta, Plane project OFS), part 3. All three are built (see "As built" at the end).

## Problem

`transform: rotate(90deg)` on a box gives the right `getComputedStyle` matrix, `matrix(0, 1, -1, 0, 0, 0)`, but the page does not show a rotated box. The box shows as if it had no transform. The same holds for `scale`, `skew` and `matrix` with a rotation, a scale or a skew part. Screenshots of correct pages look broken, and a click lands on the box where it was not rotated.

## Current state

Paint does not apply a transform at all. Layout applies the move part of it.

- The parser turns a plain move (`translateX(10px)`) into two lengths, `TranslateX` and `TranslateY`. Any other list becomes a `Grid::Transform` step list in the side list of the grids, and `TranslateX` points to it (`css/src/transform.rs:1-12`, `css/src/values.rs:510`). `transform::resolve(list, w, h)` gives the 2D matrix `[a, b, c, d, e, f]` for a border box of `w` by `h`, or `None` for a 3D step (`css/src/transform.rs:72`).
- At the end of layout, `layout/src/lib.rs:177-205` takes each box with a transform, reads `m[4]` and `m[5]` of its matrix (the move) and adds them to `rect.x` and `rect.y` of its fragment. The fragments inside move with it, because their places are relative to the parent until `fragment::absolute` (`layout/src/lib.rs:206`). The comment at `layout/src/lib.rs:194` says: "only its move counts (paint does not rotate or scale)". The other four numbers of the matrix are thrown away there.
- Paint reads the final fragment rects and knows nothing about a transform. The display list has only axis-aligned items: `Rect`, `Fill`, `Ring`, `Text`, `Image`, `Layer`, `Poly`, `Stroke` and the push and pop items (`paint/src/display.rs:48-92`). `PushClip` takes an `IRect`. `Text` has `x`, `baseline` (a whole row), `size` and a glyph cache key of (face, glyph, size, quarter pixel) (`paint/src/glyphs.rs:172`). The glyph masks are blitted with `Canvas::mask` (`paint/src/canvas.rs:519`).
- Nothing in `paint/` pays for a transform today. A page without transforms runs no extra code.
- `transform-origin` is not a property in `css/src/values.rs`, and `resolve` (`css/src/transform.rs:72-86`) multiplies the steps with no origin. So the matrix is about the point (0, 0) of the box, its top left corner. CSS turns about the middle (`50% 50%`) by default. A build must first add the origin (the default and the property), or a rotated box lands in the wrong place.

Other readers of fragment rects, which a real transform changes:

- Hit testing: `paint/src/hit.rs:87` walks the fragments in paint order and compares the point to each rect.
- Culling: `display::extents` (`paint/src/display.rs:277`) gives each fragment the bounds of itself and all inside it. A band build and `hit_test_within` skip what misses the view.
- `getBoundingClientRect`, `getClientRects` and the snapshot boxes of the agent tools read the same fragments (`bare/src/browser_rects.rs`).
- Layers: `opacity` under 1 uses `PushLayer` and `PopLayer`, which save the pixels of a rectangle behind the box and mix them back (`paint/src/display.rs:573`, `paint/src/canvas.rs:468` and `:476`). There is no second canvas.
- Pictures: `Canvas::draw_image` scales with the nearest pixel, one row of sources for each destination row (`paint/src/canvas.rs:370`). `layer.rs` scales a tile once and keeps it (`Scaled`, at most 32 MiB).

## Rules for any design

- A page with no rotate, scale or skew pays nothing: no instruction in the display-list loop and no byte for a style. One flag on the page, found in the pass over the styles that `DisplayList::build` already makes (like `page.layers`).
- A plain move stays a move in layout. It is the common case (Teams, Gmail) and it is right.
- The matrix is kept per box in a side table, not in `Fragment` or `ComputedStyle` (those sizes are checked).
- Windows behaves as Linux: the work is in `bare-paint` and `bare-layout`, with no platform code.

## Design A: transform each display-list item

The builder keeps the current matrix `M` (the product of the matrices of the open transformed boxes, about the origin of each). Each item is written already transformed.

- A `Rect` or `Fill` of a box becomes a `Poly` of four points (`Item::Poly` exists, `fill_poly_at` in `paint/src/canvas.rs:396` fills a polygon with coverage). A 90 degree step keeps a `Rect`.
- A `Text` run needs glyph masks rasterised under `M`. The cache key gets a matrix key (the four numbers cut to 1/64). One mask for each (glyph, size, matrix, subpixel). A run of rotated text then draws as separate glyphs at transformed places.
- An `Image` is resampled for each destination pixel with the inverse of `M`.
- `PushClip` takes a rectangle. A clip inside a rotated box becomes a convex polygon: the clip stack and `Canvas::fill` and `mask` all take `IRect` clips today. Every draw call would take a polygon clip, or a scratch mask.
- Cost (hypothesis, not measured): each rotated item costs its normal cost plus a matrix multiply; text costs one extra raster per new (glyph, matrix). Memory: the glyph cache grows by the number of distinct matrices (an animation that turns by a degree each frame fills it). No layer buffer.
- Weak points: the clip. Every draw call in `canvas.rs` changes. `opacity` and `backdrop-filter` inside a transformed box need their rectangles transformed, and the saved backdrop of `PushLayer` is no longer a rectangle. Large change, high risk for the ordinary path, which shares the same draw calls.

## Design B: paint the box into a layer, then blit it with the matrix

A transformed box paints its subtree as usual, but into a scratch bitmap. Then a transform blit puts the bitmap on the canvas.

- Display list: `PushTransform { r: IRect, at: u32 }` and `PopTransform`. `r` is the untransformed extent of the subtree (page pixels, from `extents`). `at` points to the matrix in a side list. The items between them are built as today, in the coordinates of the scratch bitmap (translated by `-r.x0`, `-r.y0`). The clip stack starts empty inside, with the bitmap bounds as the clip.
- Draw: `Painter::draw_view` points `canvas` at a scratch `Canvas` (a `Vec<u32>` kept in the `Painter`, grown to the largest `r`, like `saved` for layers), draws the items to `PopTransform`, then calls `Canvas::draw_transformed(bitmap, r, matrix, clip)`.
- Blit: for each destination pixel inside the transformed bounds and the clip, map back with the inverse matrix, and read the bitmap. Nearest pixel for a flip or a 90 degree step with whole numbers (the ticket case, exact, with no blur). Bilinear for any other angle or scale. Alpha weighted. Pixels outside `r` stay as they are.
- Cost (hypothesis, not measured): the box paints once at its normal cost, then the blit costs about 3 instructions a pixel for an exact step and about 15 for bilinear, times the area of the transformed bounds. A 400 by 300 box: 120,000 pixels, so 0.4 M to 1.8 M instructions for each frame. Memory: 4 bytes a pixel for the scratch bitmap: 0.5 MB for that box. A cap like `MAX_TILE` (4 Mi pixels, 16 MiB) keeps a huge box (a rotated `body`) from taking the memory: over the cap the box paints without the transform, as now.
- Text blurs a little under a bilinear blit when the angle is not a multiple of 90 degrees. A browser that paints each glyph under the matrix (Chrome with Skia) is sharper. The blur is a known gap, listed in the module doc.
- Weak points: one more scratch bitmap and its copy for each nested transformed box (a transform inside a transform paints to a bitmap that paints to a bitmap). A box that is mostly outside the window still allocates its full `r`: clip `r` to the window under the inverse matrix, then paint only that part.
- Strong points: no change to any draw call or to the glyph cache. The existing scaled-image cache already shows that Bare accepts a resampling step. The ordinary path gains two item kinds that are never made.

## Design C (a cheap first step of B): exact quarter turns and flips only

Do B, but allow only matrices whose `a`, `b`, `c`, `d` are 0, 1 or -1 (rotate 90, 180 and 270, `scaleX(-1)`, `scaleY(-1)`, and their products with a move). Other matrices keep today's behaviour (move only).

- The blit is an index map with no resampling: exact pixels, no blur, about 3 instructions a pixel.
- It covers the usual cases of the ticket: a rotated icon, a vertical label, a mirrored arrow.
- It leaves out `rotate(45deg)`, `scale(1.5)` and `skew`. They stay a gap, with the same wrong look as now.
- It is the smallest code: the blit loop plus the display-list items. B then adds the bilinear loop later without a change of design.

## Hit testing, boxes and snapshots (all designs)

- Layout keeps the rects of the boxes as it lays them out, without the rotation, plus the move as now. It writes the matrix to a side table `Layout::matrices: Vec<(u32, [f32; 6])>`, sorted by fragment index (only boxes with a rotation, scale or skew; empty on most pages). The stored matrix includes the origin, so every reader uses it as it is (see the `transform-origin` note above).
- Hit testing (`paint/src/hit.rs`): on entering a box that is in the table, map the point into the box's space with the inverse matrix, and test the box and its children there. A matrix that cannot be inverted (`scale(0)`) hits nothing. This is the same for A, B and C. Cost: one lookup for each box when the table is not empty. With an empty table, nothing.
- Culling (`display::extents`, `paint/src/display.rs:277`): the bounds of a box in the table are the bounding box of its four transformed corners, joined with its children's bounds after the same transform. Without this, a rotated box that sticks out of its parent is culled when it is on the screen.
- `getBoundingClientRect` and `getClientRects` (`bare/src/browser_rects.rs`): give the bounding box of the four transformed corners, as Chrome does. `offsetWidth`, `offsetHeight`, `clientWidth` and `scrollWidth` stay the untransformed sizes, as in Chrome.
- Snapshot boxes and `browser_act` clicks: they read `getBoundingClientRect`, so they get the bounding box of the rotated box. The middle of the bounding box is the middle of the rotated box when the origin is the middle, so a click there hits it. For a 90 degree turn the bounding box has the same area as the box. For other angles the corners of the bounding box miss the box. To verify: how `browser_act` picks its click point.
- Scroll containers: the scrollable overflow of a parent counts the transformed bounds of a child (CSS Transforms 1, "scrollable overflow"). Today it counts the untransformed rect. To check in `layout/src/scroll.rs` before code.
- Fixed boxes: CSS Transforms 1 makes a transformed box the containing block of fixed boxes inside it. To verify whether Bare does it. It is a separate gap; leave it out of this work.

## Options not chosen

- Do it in layout, as the move is done. This makes `getBoundingClientRect` right and still gives no pixels. Paint is where the pixels come from.
- Render the transformed subtree through a second `Canvas` kept for each box (a retained layer that survives frames). It saves the repaint of a static rotated box, but needs an invalidation scheme. Bare repaints the whole page each frame, so there is nothing to retain. Revisit if the layer cost shows on a journey.

## Recommendation

Build C first, as the first PR of design B: the display-list items `PushTransform` and `PopTransform`, the scratch bitmap with a cap, the exact blit for quarter turns and flips, the side table in layout, and the hit-test, extents and `getBoundingClientRect` changes. Then, in a second PR, add the bilinear blit for any angle and scale. Do not build A: it changes every draw call and the glyph cache, and gives a sharper result only for text at an angle.

Reasons: it costs nothing on a page without a rotation (one flag, set in the style pass that exists). It leaves the draw calls and the glyph cache alone. The first PR fixes what the ticket shows (`rotate(90deg)`) with exact pixels. The cost of the layer is a pixel count that we can cap and measure.

## Verification plan (for the build)

- Tests: a 100 by 50 box with a red left half and `rotate(90deg)` about its middle paints a 50 wide, 100 tall red top half (pixel checks). `scaleX(-1)` mirrors. `hit_test` at a point inside the rotated box, and outside the old box, returns the box. `getBoundingClientRect` of the rotated box is 50 by 100.
- Cost gate (`CLAUDE.md`): the rows of paint and layout under `cost_matrix.sh -g`; a page with no rotation must show no change over +0.5%. A new row: a page with 100 rotated boxes of 100 by 100.
- Memory: peak RSS of the new row, with and without the cap.

## Not measured

All costs above are estimates from the code, not measurements. Nothing was built or run for this document. The scrollable overflow of a transformed child, the containing block of fixed boxes and the click point of the agent tools are marked "to verify" and need a check before the build.

## As built

- `transform-origin` (one picture property, `Grid::Origin`). Quarter turns and flips: exact pixels, no resampling. Any other matrix that can be undone (rotate by an angle, scale, skew): a bilinear sample.
- The canvas has no alpha. A turn by a quarter pulls the backdrop through the matrix into the bitmap, draws the box over it and puts each pixel back. Any other matrix draws the box twice, over white and over black, and takes the alpha from the difference. This costs two paints of the box.
- A matrix that cannot be undone (`scale(0)`) is a plain move, as before. Not built: a fixed box inside a transformed box, scroll overflow of a transformed child, the used-pixel value of `getComputedStyle(el).transformOrigin`.
- Progress notes with the measured costs: `progress/2026-12-02-transform-origin.md`, `progress/2026-12-02-paint-transform-turns.md`, `progress/2026-12-02-paint-transform-general.md`.
