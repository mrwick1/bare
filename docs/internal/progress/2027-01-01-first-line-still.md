# first-line-still: a `::first-line` rule does not make each move a layout

## Problem
On tailwindcss.com almost each frame laid out the page two times. One small dot of the page has a CSS animation that only scales and fades it.

The cause is one line in `cascade_inner`. When a sheet has a `::first-line` rule, each change of paint and each transform counted as a change of the layout. Tailwind sites can have such a rule. It is enough that the rule is in the sheet: no element must match it.

A window frame (`Browser::refresh`) had the opposite bug. It did not count a color at all. A text that got a color of its own in a first line kept its old size: 364 pixels were wrong in the test.

## Design
Layout reads one paint property for a first line: the color of a text (`Tree::line_style`). A text with a color of its own gets no first-line style.
- `Styles` keeps one bit: an element got a style for `::first-line`.
- `Styles::change_of` gives `Layout` for a new text color when the bit is set. All other changes keep their own class.
- A script read and a window frame use the same answer, so the frame is right too.

## Numbers
Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Base 2df2a4115. New process, no caches.

| case | runs | before | after |
|---|---|---|---|
| tailwindcss.com, layouts of the page | 1 | 128 | 27 |
| tailwindcss.com, instructions, median [min-max] | 5 | 4,434 M [4,262-4,455] | 4,073 M [3,872-4,200] |
| tailwindcss.com, wall time, median [min-max] | 10 | 1.43 s [1.34-2.29] | 1.46 s [1.27-2.14] |
| local: 3,000 rows, 200 moves with a read after each | 3 | 1,293 M | 656 M |
| local: the same, time to open | 3 | 83-85 ms | 45 ms |

The wall time of tailwindcss.com does not change: most of it is network and the wait for a still picture.

animejs.com, linear.app, stripe.com (5 runs each) and news.ycombinator.com: no change outside the spread. linear.app had a longer wall time in the first 12 runs. In 16 more runs that took turns the medians are 4.75 s and 4.72 s.

Cost rows (`style_load`, `cssom_load`, `sheets_load`, `animate_load`, `geometry_load`, `shadow_load`: 38 rows, glibc): all within 0.1%. The jemalloc side was skipped.

Pictures: 12 live sites. On 11 of them two runs of the base give the same picture, and base and new do too. github.com differs in the same area with two runs of the base.

## Tests
`browser_first_line_still_tests.rs` (2 tests). Both fail on the base. The other first-line, transform, kept layout, frame, container and motion tests of `bare` pass (102 tests), and 111 cascade tests of `bare-css`.

## Not tested
The jemalloc side of the cost rows, the full test run of `bare`.
