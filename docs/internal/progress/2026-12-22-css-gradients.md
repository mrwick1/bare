# CSS gradients

Issue #1210. Design: [../design-css-gradients.md](../design-css-gradients.md).

## What changed

- `linear-gradient`, `radial-gradient`, `conic-gradient` and their `repeating-` forms are read, computed and drawn, as `background-image` and in `background`. `getComputedStyle` gives their text.
- The gradient of the root or `body` covers the canvas. Round corners cut a gradient. A button with a gradient loses its native look.
- Fix: `Styles::change` did not see a changed gradient or `box-shadow` between two cascades. A `:hover` that changed only that value was not drawn again.

## Cost

Instruction counts: `tools/js/cost_matrix.sh`, 222 rows (`bare-stress` and the `style`, `cssom`, `sheets`, `browser` and `geometry` load rows), base a579b25b, 3 runs for each row. No row is over +0.5%. Mean +0.014%. The largest is +0.379% (`bare-stress run block-deep-over-limit 20000`).

Draw time of one 1920x1080 box, `Painter::draw`, release, 21 draws, AMD Ryzen 9 5900HX. The machine was loaded (load average 17 to 43), so these wall times are only a guide.

| Background | Median ms before the strip | Median ms |
| --- | --- | --- |
| solid color | 0.61 | 0.28 |
| linear, down | 0.46 | 0.31 |
| linear, right | 1.13 | 0.31 |
| linear, 45deg | 20.35 | 6.57 |
| repeating stripes, 45deg | 14.90 | 10.39 |
| radial | 26.32 | 9.40 |
| conic | 51.61 | 31.84 |
| translucent linear, 45deg | 28.62 | 13.74 |

The solid color row does not use the strip. Its change shows the noise of the machine.

Memory: no pixel memory. A draw makes a strip of at most 64 Ki colors (256 KiB). The painter keeps at most 64 KiB of it between draws.

## Tests

`crates/css/src/gradient_tests.rs`, `crates/bare/src/browser_gradient_tests.rs`, `crates/paint/tests/gradient.rs`. A page with each kind was painted with `bare --paint` and looked at.

## Not tested, gaps

- No pixel compare with Chrome. This machine has no Chrome.
- Not tested in a window, on a real site, on Windows, or after a rebase on the newest main.
- Peak memory and time to ready were not measured.
- Not drawn: a gradient as `mask-image`, `-webkit-` gradients, `min()` or `max()` in a stop, layers after the first. `in <color space>` mixes in sRGB.
- Conic is the slowest kind: the angle of each pixel is not vectorized.
- Not part of this work, found here: `element.style.backgroundImage = ...` does nothing, for `url()` too. `setProperty` works.
