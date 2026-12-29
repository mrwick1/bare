# A change of transforms only lays nothing out

A `transform`, `translate`, `rotate` or `scale` moves a box after layout: no box gets another size or another place in the flow. Before, each such change
made a layout. It copied the kept boxes, and then the page index and the lists around it were made again. A page that moves one box in each frame, and reads a place or
has an observer, did this 60 times a second.

Now the cascade tells the three kinds apart: `Change::Paint`, `Change::Move` and `Change::Layout`. For `Move`, `bare_layout::layout_moved` takes the boxes of the last
layout from before their moves, and puts the moves on them again. The index from element to box is kept. When the move brings or removes a scrollbar of the page, the page is laid out for the new
window, as before.

The value that an animation shows is in the styles, so it has its own mark (`Mark::Animated`), and it does not count as a change of the document for layout. A part of an SVG
drawing still counts, as its `style` attribute does.

## A crash that the tests found

A box with `scale` or `rotate` wholly out of the window, inside another box with a transform, stopped the program: "range start index 1800 out of range for slice of length 400" in
`crates/paint/src/smooth.rs`. Main has it too. The painter now stops when no pixel of the canvas can be reached.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Instructions of the user part of `bare-drive`, 3 runs each, base main 561b3061a. A page of 2,000 rows (8,003 boxes) for 3 s,
about 180 frames.

| Page | before | after |
|---|---|---|
| `requestAnimationFrame` only, nothing read | 60, 59, 59 M | 60, 59, 59 M |
| a script sets `transform` in each frame and reads a rectangle | 1,725, 1,680, 1,680 M | 582, 582, 581 M |
| the same with an `IntersectionObserver` and a `ResizeObserver` | 1,686, 1,686, 1,686 M | 588, 588, 588 M |
| the same with `rotate()` | 1,755, 1,755, 1,755 M | 655, 655, 655 M |
| a CSS animation, and a script reads a rectangle | 1,557, 1,557, 1,557 M | 592, 592, 592 M |
| all of them, and the scrollbar comes and goes | 6,980, 6,980, 6,980 M | 5,864, 5,864, 5,864 M |

Without the cost of the page itself (first row), a frame costs 9.0 → 2.9 M instructions.

Nine real sites (wikipedia.org, github.com, theguardian.com, react.dev, bbc.com, linear.app, notion.com, developer.mozilla.org, news.ycombinator.com; 3 loads each side) are equal in every pixel.
stripe.com gains nothing: 24.7 to 29.7 G before and 24.9 to 29.7 G after, 5 loads each side. Only 1 of its about 460 to 670 layouts was for transforms only.

## Cost rows

42 rows of layout, style, scroll, observers and scheduling against main eb355b8a4: mean change -0.002%, the largest is +0.171% (`browser_load event 1`). No row is over the rule.

## Tests

`browser_transform_move_tests.rs`: 6 tests. No layout after a new transform and in the frames of an animation; a transform together with a size; a scrollbar that comes and goes; the crash. One test makes
random changes of transforms, styles, classes and texts, and compares all reads and all pixels of each step with a page that makes everything again.
