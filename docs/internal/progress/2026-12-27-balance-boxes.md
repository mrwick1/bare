# `text-wrap: balance` with boxes in the lines, and exact stop opacity

2026-12-27. Branch `fix/balance-atoms`, base `166f6595d`.

## What changed

- **Balance.** Bare made the lines even only when they held text and nothing else. A line with an `inline-block` or a picture kept the plain breaks. The search counts the lines again at each step, and that laid out each box again. Now the search takes only the width of a box and does not lay it out (`Cx::counting` in `crates/layout/src/inline.rs`). So the cost of a step does not depend on what is in the boxes. A float or a box out of the flow in the lines still turns the balance off.
- **Stop opacity.** An SVG gradient cut the alpha of each stop to 255 steps before it mixed the colors. Chrome keeps the `stop-opacity` as it is. `Server::stops` now has the alpha as a number from 0 to 1.

## Pixels

Pixels that differ from Chrome 159, screen of 1280 by 900.

| Page | Before | After |
| --- | ---: | ---: |
| nodejs.org | 10,024 | 8,558 |
| linear.app | 476,489 | 475,532 |
| lab page of flat stops | 20,764 | 0 |
| lab page of a radial mask | 77,073 | 71 |

New tests: `crates/layout/src/text_balance_tests.rs` and `a_stop_keeps_its_opacity_as_it_is` in `crates/paint/tests/svg_gradient_edges.rs`.

## Cost

Not measured. The new code runs only for a block with `text-wrap: balance`. All other lines pay for one flag per box in a line.
