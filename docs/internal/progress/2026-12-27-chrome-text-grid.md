# Text and lengths are on the 1/64 px grid of Chrome

Goal: about 30 real pages with the same pixels as Chrome. After the letters, their places come next.

## What Chrome does

Measured in Chrome 159 with `getBoundingClientRect`, and read in the Blink and Skia sources:

- The width of each text item goes up to the next 1/64 px. The next item starts there.
- A centered line starts at half the free room, cut down to 1/64 px.
- The font size of the letters is cut down to 1/64 px: 13.7 px gives 13.6875 px. `line-height` keeps 13.7 px.
- A length or a percent is cut to 1/64 px towards 0 (`LayoutUnit`).
- Skia shortens a text color to 3 bits for each channel, and then computes how bright it is.
- The points of a slanted letter are rounded first. They lean after that, with no second rounding.
- An underline covers a part of the pixel at each end. It leaves the tails of letters free: the thickness of the line at each side
  (`text-decoration-skip-ink: auto`). A strike-through has its middle at one third of the ascent above the baseline.

## Design

- `font::lu_up` rounds the end of a text item. `inline.rs` uses it when an item does not go on, and `intrinsic.rs` uses the same rule: a box that
  shrinks to its text must not wrap it.
- `block::resolve` cuts lengths and percents: it is the one place that reads them.
- `Metrics::scale` cuts the font size once for all pieces of a text.
- `glyphs::gap` keeps the gap of a letter for each size and thickness. Letters that stand on the baseline are not looked at.
- Most words follow a space of the same text. `commit_ready` now joins such a word with no list of items.

## Result

Test pages with the same fonts in both browsers: plain, bold, linked, centered and mono text at 13 to 16 px have 0 other pixels. Slanted text has
one letter that differs. Underlines differ by 1 of 255 at their ends.

The 30 pages with the same fonts: mean of clearly other pixels 7.11% before, 6.89% after the grid. The other causes hide most of the gain.
The Rust book page: 0.72% before, 0.43% after.

Cost: 156 layout rows of the cost matrix (2b0c4784 against this change, instructions, archMachine). The mean is about 0. Text in paragraphs is
cheaper: `inline-paragraph 200000` -8.5%, `flex-nested-rows-text 20000` -5.2%. Rows over the rule under both allocators:

| Row | glibc | jemalloc |
|---|---|---|
| inline-pre-lines 200000 | +3.77% | +3.68% |
| inline-pre-lines 20000 | +3.26% | +2.76% |
| table-many-columns 5000 | +2.28% | +2.11% |
| table-rowspan-grid 5000 | +1.41% | +1.38% |
| table-many-rows 200000 | +1.02% | +1.03% |
| table-collapse 100000 | +1.07% | +1.08% |
| table-many-tables 20000 | +1.04% | +1.04% |
| inline-breaks 200000 | +1.00% | +1.00% |
| flex-row-many-items 20000 | +0.94% | +0.92% |
| table-colspan-chain 10000 | +0.93% | +0.92% |
| table-percent-columns 100000 | +0.87% | +0.89% |
| grid-auto-fill 50000 | +0.78% | +0.77% |
| inline-blocks-many 200000 | +0.61% | +0.59% |

The table rows, `inline-breaks`, `grid-auto-fill` and `inline-blocks-many` were measured before the last step (`Metrics::scale`), which made the rows measured after it cheaper.
The paint rows (`load`) are 0.0 to -0.7%.

## Not tested

- The full cost matrix. Wall time.
- The gaps of dotted, dashed and wavy underlines against Chrome.
- Text in vertical writing modes against Chrome.
