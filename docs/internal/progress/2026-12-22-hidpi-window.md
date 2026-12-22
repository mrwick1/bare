# HiDPI step 3: the window takes the output scale

Design: [design-hidpi.md](../design-hidpi.md). Tracker: [daily-browser.md](../daily-browser.md), M1. Step 2: [2026-12-22-hidpi-paint.md](2026-12-22-hidpi-paint.md).

## Change

- `bare-window` binds `wp_fractional_scale_manager_v1` and `wp_viewporter` when the compositor has both. The buffer is `redraw::device_size(logical, scale)`: the logical size times scale / 120, rounded half away from zero. The viewport destination is the logical size. Without the two globals, the whole-number scale of `scale_factor_changed` goes to `set_buffer_scale`.
- `App::scale(s)` comes before the `resize` that follows a scale change. `resize` gives buffer pixels.
- `Page`, the `--window` file viewer, `Shell` and the hosted page divide the buffer size by the scale for the CSS viewport and set the painter scale. Pointer positions stay in logical pixels, which are CSS pixels, so hit tests do not change.
- The text of a form field and the shell overlay (command line, hint labels, page list) draw at the scale.

## Tests

- `crates/window/src/redraw_scale_tests.rs`: 4 tests of `device_size`. They failed before the function existed.
- `crates/bare/src/page_scale_tests.rs`: a window page at scale 2 and 1.5 lays out in CSS pixels and fills the buffer.
- `bare-window` lib (26) and `lifecycle`, and the `shell_` tests of `bare` (37) pass.

## Real window

Nested Hyprland 0.57.2 on a hidden workspace, headless output `HC` 1920x1080, `grim`. Page: text at 16 px and 12 px, a box, a text field. The measure is the share of ink pixels (grey below 215) that are partial (grey above 40), in a 1240x320 crop of the text.

| Build | Scale | Ink pixels | Partial | Partial / ink |
| --- | --- | ---: | ---: | ---: |
| main 7ee964ca | 1.5 | 9,222 | 8,932 | 0.969 |
| this branch | 1.5 | 6,229 | 3,214 | 0.516 |
| main 7ee964ca | 2 | 25,391 | 24,388 | 0.960 |
| this branch | 2 | 17,201 | 7,422 | 0.431 |

On main the compositor scales a 1x picture, so nearly every ink pixel is blurred. With this branch the text is drawn at the device size. One run per case; the picture is deterministic. Through the shell at scale 2 (an HTTP page), the hint labels, the command line and the field text are drawn at the right size, by eye.

## Cost rows

Same rows and base as step 2 (base 7ee964ca, which does not have step 2). `scroll_load 10000 300` +0.001%, `scroll_load 1000 300` +0.015%, `sticky_load 100 100` +0.079%. These are the numbers of step 2: step 3 adds nothing to them.

## Not tested

- A scale change while the window is open (moving the window to another output).
- A compositor with a whole-number scale and no fractional scale protocol.
- `devicePixelRatio` and the `resolution` media feature still give 1: step 4.
