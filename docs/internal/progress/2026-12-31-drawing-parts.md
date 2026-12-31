# A change inside a drawing lays nothing out

The shapes in an `<svg>` make no boxes. Only paint reads them. But a changed attribute or an animation of a shape counted as a layout change. On stripe.com a script animates the `width` of a `rect` and a spinner turns in a drawing, so Bare
laid out part of the page in each animation frame, and again for each script read.

## Design

- `Document::in_drawing` tells if an element is an SVG element inside an `<svg>`. An attribute of such an element is a quiet one: it does not move `layout_revision`.
- An animation of an SVG element marks the pixels (`Mark::Pixels`), as a canvas does, and not a picture of another size.
- A style change of such an element that layout would read becomes a paint change, in the window frame and in the cascade of the script reads.
- The `<svg>` element itself is a box of the page. Its size and its transform work as before.

A node that is added, removed or gets another text inside a drawing still lays out.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs of the local pages, 4 of stripe.com. Before: main 05fc1bfbb. Both sides were built on the Mac. M is a million instructions. The local page has 1,500 rows and a line chart that grows in 120
animation frames.

| Page | Before (M) | After (M) |
| --- | --- | --- |
| Chart, a script reads a size in each frame | 514 | 336 (1.5x) |
| Chart, no read | 50 | 50 to 51 |
| stripe.com, load and picture | 13,601 to 14,519 | 13,356 to 13,393 (-6% to -8% of the usual 14,300 to 14,500) |

The picture of the chart is the same, pixel for pixel. stripe.com moves by itself, so its pictures cannot be compared.

Cost rows of `browser_load`, `animate_load`, `style_load`, `scheduler_load` and `observer_load`: 37 rows, none over the rule. `browser_load svg 10` is +0.37% under glibc. The rows were not measured under jemalloc: the tool skips it when glibc is within the rule.

## Checks

- `browser_drawing_mark_tests.rs`: eight changes inside a drawing (attribute, class, style, `display`, transform) and an animation of a part run no layout. Each picture is the one of a page that is painted from nothing. On main this test fails.
- A change of the size of the `<svg>` lays the page out. `getBoundingClientRect` of the parts and of the text below is right after each change.
- 179 tests with `svg`, `pixels_mark`, `motion`, `anim`, `restyle`, `damage` or `observer` in their name pass, and all tests of `bare-html`.
