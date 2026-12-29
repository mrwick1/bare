# Layers draw once, on clear pixels

2026-12-27. Branch `fix/clear-layers`, base `f9584e066`.

## The problem

The canvas forced each pixel to be opaque. So a box with a filter, a blend mode, a mask or a turn could not have an alpha of its own. Bare drew such a box two times, over white and over black, and computed the alpha from the difference. `opacity` mixed the box with the page behind it. Both ways give other colors than Chrome, by 1 to 25 levels.

## The design

- **The canvas keeps the alpha.** The formulas of Skia keep an opaque pixel opaque without help. The canvas now computes all four channels with them (`canvas.rs`, `gradient.rs`).
- **One draw.** `Canvas::open` keeps the pixels behind the box and clears them. The box draws once. Then `restore` (opacity) or `effect::draw` (masks) puts it over the kept pixels. Filters and turned boxes use a clear bitmap (`effect::matte`, `smooth.rs`).
- **A fade around one shape is no layer.** Chrome puts the opacity in the color of the shape. `DisplayList::close_layer` does the same. Text stays in a layer, as in Chrome.
- **A blend mode is the outermost effect of its box.** It now holds the opacity too. Before, a turned box or a faded box mixed with its own empty layer.

A clip path alone still draws on the page and gives back what is outside.

## Pixels

Pixels that differ from Chrome 159, screen of 1280 by 900.

| Page | Before | After |
| --- | ---: | ---: |
| lab page of 26 layers | 101,548 | 36,931 |
| nodejs.org | 18,465 | 10,024 |
| wikipedia | 1,253 | 1,220 |
| go.dev | 791 | 417 |
| the SVG fixture | 18 | 7 |

vuejs.org, react.dev, tailwindcss.com, getbootstrap.com and github.com have the same numbers as before.

The new test `crates/paint/tests/clear_layers.rs` holds the values of Chrome. Three older tests had 1 level more for a group with opacity. Chrome 159 gives the new values.

## Cost

Instructions of one more frame that moves the whole page and its screenshot, against the base build. Fewest of 3 runs, on this desktop.

| Page | Change |
| --- | ---: |
| lab page of 80 faded and masked boxes | -37.4% |
| lab page of 26 layers | -33.7% |
| nodejs.org | -31.8% |
| react.dev | -15.1% |
| tailwindcss.com | +1.7% |

Live pages vary between runs. Hypothesis: the +1.7% of tailwindcss.com is that. No row of `cost_matrix.sh` covers painting.

## Gaps

- A faded gradient and a faded square border are one shape in Chrome. Here they stay in a layer (±1).
- `filter` colors can differ by 1 or 2 levels.
- A box with a scale or a rotation still draws as a bitmap.
