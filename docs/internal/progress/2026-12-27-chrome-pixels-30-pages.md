# Layout, CSS and paint fixes from 30 real pages

2026-12-27. Branch `fix/pixel-layout-bugs`, base `7cd6d57b`.

We drew 30 public pages in Bare and in Chrome 159 at 1280 by 900 with the same fonts, and fixed what differed.

## What changed

Layout:

- A picture keeps its ratio with `min-` and `max-` sizes, percent heights, and in flex and grid containers.
- An absolute box in a flex or grid container rests where `align-*` and `justify-*` put it.
- `<br clear>`, `<center>` and `align` work as in Chrome: they also move blocks.
- List markers are drawn shapes with the size and place of Chrome.
- `scrollbar-width: thin` takes 10 px. Spaces are no flex or grid item with `white-space: pre`.
- `aspect-ratio` beats `top` and `bottom` of an absolute box.

CSS:

- Relative colors (`rgb(from ...)`), math in colors, and `light-dark()` in a shorthand of a script.
- Colors out of sRGB are cut channel by channel, as in Chrome.
- `:lang()`, `:dir()`, `:open`, and the names of states that no element has here.
- `var(-x)` drops the declaration.

Paint:

- Boxes with one `z-index` are painted in tree order. Before, absolute boxes came last, so crates.io lost its content.
- Rounded borders, shadows, circles and thin lines have the pixels of Skia (`round.rs`, `hair.rs`).
- Pictures are scaled with the filter of Chrome (`resize.rs`).
- SVG `<use>`, natural sizes and units.

`browser_resize_device_box_tests` failed on main: it expected 100.4 px. Layout keeps 1/64 px, and Chrome also reports 100.390625 px.

## Pixels

Share of pixels that differ from Chrome with the same fonts. "Clear": by more than 32 of 255. Web fonts are on in both browsers. A page can change between two loads, so small steps are noise.

| Page | Any | Clear |
| --- | --- | --- |
| Hacker News | 0.22 | 0.07 |
| Bootstrap album | 0.65 | 0.04 |
| Python docs | 0.69 | 0.50 |
| rust-lang.org | 0.95 | 0.55 |
| GitHub linux | 1.15 | 0.10 |
| Wikipedia CSS | 2.97 | 1.59 |
| Next.js | 5.38 | 0.17 |
| crates.io | 19.94 | 1.75 |
| Node.js | 27.59 | 0.36 |
| Linear | 41.75 | 0.81 |

28 pages: mean 8.57 any, 2.00 clear. No page is identical yet. Stripe and gnu.org gave no picture in this run: Stripe waits for its fonts, and Chrome timed out on gnu.org.

## Cost

Instructions against `7cd6d57b`, one run for each row (callgrind gives the same count each time), glibc. No row is over the rule.

| Rows | Change |
| --- | --- |
| `bare-stress`: inline, flex, grid, table, text (29 rows) | -1.45% to +0.47% |
| `style_load` (against `c7c6f77b`) | -0.04% to +0.30% |
| `cssom_load`, `sheets_load` (against `c7c6f77b`) | -0.35% to +0.28% |
| `bare-paint` example `load` (5 cases, both allocators) | -1.2% to +0.18% |

Not tested: test262 (no change in Vex), wall time, Windows.
