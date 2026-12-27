# `overflow` of an `<svg>`, and gradient colors with fractions

2026-12-27. Branch `feat/svg-overflow`.

## What changed

- An `<svg>` with `overflow: visible` draws outside its box, also when the box is 0 by 0. Before, the box always cut the drawing. Next.js puts a glow of its first screen in such an `<svg>`.
- The computed `overflow` of an `<svg>` is `hidden`, from the browser style sheet, as in Chrome. The attribute `overflow` is a presentation attribute. An `<svg>` never scrolls.
- A color stop from a color function keeps its fractions: Chrome mixes the numbers before the rounding to bytes. The one exception is the alpha of `rgb()` without `from`, which is a byte. Before, each stop was a color of four bytes, and a slow gradient was 1 level wrong in many places.

## Limits

- The hit test looks only inside the box of the `<svg>`.
- A drawing outside its box can be left out when only a band of a long page is painted, because the band looks at the box.
- A mix in `oklab` or `oklch` still differs by 1 level in some pixels of our test page.

## Checks

Compared with Chrome 159, headless: the test page with overflowing drawings has no different pixel. Different pixels at 1280 by 900: `ui.shadcn.com` 1.70% before, 0.97% after. `nextjs.org` 5.45% before, 5.41% after.

Tests: `crates/paint/tests/svg_overflow.rs`, `crates/css/src/gradient_fine_tests.rs`.

## Cost

Instructions, base `6ebbe09a`, 84 rows of `style_load`, `scroll_load`, `sheets_load`, `cssom_load`, `geometry_load`, `browser_load` and `bare-stress` (blocks, depth, classes), one machine, one run for each row. The mean change is +0.015% under glibc. No row is over the rule.
