# Design: HiDPI and fractional scale

Status: proposed, 2026-12-22. Milestone M1 of [daily-browser.md](daily-browser.md).

## Problem

Paint draws one pixel for each CSS pixel. The Wayland window keeps the buffer scale at 1 (`wayland.rs`, `scale_factor_changed` does nothing). On an output with a scale of 1.5 or 2, the compositor enlarges the picture. Text and edges are blurred. Most laptop screens use a scale above 1.

## Current design

- Layout gives fragments in CSS pixels (`f32`).
- `DisplayList::build` turns them into items in whole CSS pixels (`IRect`, text `x` as `f32`, `baseline` as `i32`).
- `Painter::draw_view` walks the items (`items` in `crates/paint/src/lib.rs`) and calls the `Canvas` primitives. The canvas is the shared-memory buffer of the window. One canvas pixel is one CSS pixel.
- The window gives `App::resize(w, h)` in surface pixels. Wayland pointer positions are in surface-local logical pixels.

## Options

### A. Scale at the draw step (chosen)

The display list stays in CSS pixels. `Painter` gets a device scale `s`. `items` maps each item to device pixels just before it calls the canvas: a rectangle edge `e` goes to `round(e * s)`, text goes to `x * s`, `baseline * s` and `size * s`, a point goes to `(x * s, y * s)`. The canvas primitives do not change. They work in device pixels.

- Time: the map is a few multiplies for each item. The fill work grows with the device pixel count (`s²`). That cost is in the nature of a sharper picture. At `s = 1` one branch skips the map, so the cost rows do not move.
- Memory: the buffer grows by `s²`. The display list does not grow.
- Edges: two boxes that touch in CSS pixels touch in device pixels too, because both edges go through the same `round(e * s)`. No gap and no overlap.
- Glyphs: the glyph cache rasterizes at `size * s`, so text is sharp. The cache key holds the size already.
- This is how Chrome, Firefox and WebKit do it: layout and the display list in CSS pixels, a device scale at raster time (Skia and WebRender apply it as a transform).

### B. Zoom in layout

Lay out with every CSS length times `s`. The display list is then in device pixels.

- Breaks the CSS pixel for scripts: `getBoundingClientRect`, `innerWidth`, media queries and `vw` would all need a divide.
- Every length in layout and style would need the factor. Much more code to change and to test.
- Rejected.

### C. Draw at 1x, let the compositor scale

This is the current state. It is blurred. Rejected.

## Plan

1. Paint (`crates/paint`): `Painter::scale` (default 1). `items` maps rectangles, shapes and radii, points and stroke widths, text, spacing, clips, layers, blur sigma, scrollbar sizes and scroll offsets. The transform paths (`turned`, `smooth`) and `background-image` layers get the scale in their own step, if the first step is too large.
2. Window (`crates/window`): bind `wp_fractional_scale_manager_v1` and `wp_viewporter` when the compositor has them. Keep the logical size from `configure`. The buffer is `round(logical * scale / 120)` pixels. The viewport destination is the logical size. With no fractional scale protocol, use the integer `wl_surface.preferred_buffer_scale` and `set_buffer_scale`. `App::resize` gets the device size and the scale.
3. Page and shell (`crates/bare`): the page viewport is the logical size, in CSS pixels. The painter scale is the window scale. Pointer events are in logical pixels already, so hit tests do not change. The shell overlay (command line, hints) draws through the same scale.
4. `devicePixelRatio` and the `resolution` media feature give the scale.

## Check

- Unit: a page painted at `s = 2` has each box at twice its edges, and the text glyphs at twice the size. A picture at `s = 1` is the same as today (hash).
- Real window: a nested Hyprland with a headless output at scale 2, then at 1.5. `bare --window` on a text page, then a screenshot. A glyph edge has at most one pixel of partial coverage, and no two-pixel blur.
- Cost: the `cost_rows.txt` rows of paint at `s = 1`.

## Not in scope

GPU raster, per-monitor scale changes while a frame is busy (the next frame takes the new scale), and zoom (Ctrl +). Zoom can use the same scale later.
