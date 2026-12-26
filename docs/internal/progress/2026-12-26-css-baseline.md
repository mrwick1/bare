# All Baseline CSS properties

Branch `feat/css-baseline`. Goal: Bare supports each CSS property that is "widely available" in Baseline (npm package `web-features` 3.51.0, 391 properties, `tools/css/baseline.tsv`).

## Result

| Check (`tools/css/compare.py`) | Before (`f3be9102`) | After |
| --- | --- | --- |
| `support`: properties that `CSS.supports` accepts | 206 of 391 | 391 of 391 |
| `probes`: small pictures that are close to Chrome | 43 of 111 | 105 of 111 |

Of the 6 other probes, 5 test properties that are not in Baseline. One is `paint-order` (hypothesis: only the font differs).

## Design

- A property that many elements use has a slot in the style. A rare property is in one interned set (`crates/css/src/rare.rs`): an element that uses none has one number for all of them.
- Each style has bits for the groups of rare properties that it uses. A page keeps the union (`Styles::groups`, `Tree.used`), so a page that uses no property of a group pays one test.
- Animations and transitions are sampled on demand, at most one time in 16 ms.
- A soft `box-shadow` is one Gaussian (`crates/paint/src/shadow.rs`).

## Fixes from the page comparison

Eight public pages were compared side by side with Chrome (first screen only). These differences were fixed: `text-overflow: ellipsis` for text in a link or a span, a closed `<dialog>` that showed, `sup` and `sub`, the text for screen readers in `content`, percentages for the place of SVG text, and `bgcolor` on tables. `style.font` with a list of families threw an error after `families.rs` came in. It works now.

## Properties that are read and change nothing

`NO_EFFECT` in `crates/css/src/rare.rs` lists them with the reason. The groups: page breaks, the properties of SVG filters, `content-visibility: auto`, the font feature properties, `line-break`, `math-style`, `overscroll-behavior`, `touch-action`, `print-color-adjust`, `text-rendering`, `shape-rendering`, `text-decoration-skip-ink`, `unicode-bidi` and `will-change`.

## Cost rows

Machine: AMD Ryzen 9 5900HX, shared. Base: `c74a5e11` (main). `cost_matrix.sh -j 10`, minimum of 3 runs for each row.

- Layout, style, scroll and most host rows: 269 rows, mean -1.48%, 85 rows over +0.5% under both allocators.
- The other host rows: 113 rows, mean -0.27%, 8 rows over.
- 20 rows did not run. `console_load retain` (2 rows) fails on the base too. The other 18 are Vex rows that were not built: this branch does not change Vex.
- Not measured: wall time, peak memory and the public journeys.

The rows that are over (glibc / jemalloc):

| Row | Base | New | Change |
| --- | --- | --- | --- |
| `geometry_load dashboard 1` | 15,810,001 | 16,333,691 | +3.31% / +3.29% |
| `text-chinese 1000000` | 609,073,085 | 628,122,220 | +3.13% / +3.13% |
| `text-chinese 100000` | 63,725,407 | 65,675,092 | +3.06% / +3.06% |
| `floats-stack 20000` | 142,546,474 | 146,806,601 | +2.99% / +2.99% |
| `floats-stack 2000` | 17,539,454 | 18,040,166 | +2.85% / +2.83% |
| `text-accents 1000000` | 950,355,753 | 973,406,210 | +2.42% / +2.42% |
| `text-accents 100000` | 97,854,866 | 100,206,459 | +2.40% / +2.40% |
| `floats-alternate-clear 2000` | 39,893,212 | 40,726,546 | +2.09% / +2.09% |
| `floats-alternate-clear 20000` | 368,466,355 | 376,105,061 | +2.07% / +2.07% |
| `grid-sparse-spans 5000` | 122,549,820 | 125,014,209 | +2.01% / +2.01% |
| `text-pre-tabs 10000000` | 1,015,014,560 | 1,035,063,661 | +1.98% / +1.98% |
| `inline-blocks-nested 40` | 4,499,280 | 4,588,134 | +1.98% / +1.95% |
| `grid-sparse-spans 50000` | 1,178,136,064 | 1,201,311,448 | +1.97% / +1.97% |
| `text-pre-tabs 1000000` | 104,318,838 | 106,369,721 | +1.97% / +1.97% |
| `block-nested-collapse 20` | 4,056,775 | 4,136,431 | +1.96% / +1.95% |
| `block-deep 40` | 4,139,401 | 4,220,396 | +1.96% / +1.87% |
| `inline-deep-spans-many-lines 100` | 4,370,885 | 4,455,026 | +1.93% / +1.88% |
| `grid-dense 5000` | 131,238,213 | 133,692,828 | +1.87% / +1.87% |
| `grid-dense 50000` | 1,262,348,652 | 1,285,867,814 | +1.86% / +1.86% |
| `style_load shorthand 10` | 1,027,055,900 | 1,045,155,706 | +1.76% / +1.76% |
| `position-many-absolute 2000` | 37,242,593 | 37,894,306 | +1.75% / +1.75% |
| `position-many-absolute 20000` | 336,397,519 | 342,276,217 | +1.75% / +1.75% |
| `grid-absolute-children 2000` | 44,047,647 | 44,795,795 | +1.70% / +1.71% |
| `overflow-nested-auto 20` | 4,087,997 | 4,157,354 | +1.70% / +1.75% |
| `grid-absolute-children 20000` | 402,053,966 | 408,867,986 | +1.70% / +1.69% |
| `grid-auto-fill 5000` | 63,504,019 | 64,570,842 | +1.68% / +1.68% |
| `grid-auto-fill 50000` | 598,656,067 | 608,552,307 | +1.65% / +1.65% |
| `inline-blocks-nested 400` | 8,184,889 | 8,317,362 | +1.62% / +1.65% |
| `flex-column-many-items 2000` | 25,103,650 | 25,503,670 | +1.59% / +1.60% |
| `flex-column-many-items 20000` | 215,258,753 | 218,538,513 | +1.52% / +1.52% |
| `block-nested-collapse 200` | 5,173,525 | 5,248,885 | +1.46% / +1.43% |
| `grid-inline-grids 20000` | 1,102,998,402 | 1,118,502,711 | +1.41% / +1.41% |
| `floats-in-a-line 2000` | 32,027,702 | 32,475,766 | +1.40% / +1.40% |
| `grid-inline-grids 2000` | 113,984,335 | 115,573,853 | +1.40% / +1.39% |
| `position-absolute-in-each-relative 2000` | 44,114,030 | 44,702,158 | +1.33% / +1.34% |
| `inline-deep-spans-many-lines 1000` | 8,278,509 | 8,388,365 | +1.33% / +1.28% |
| `boxes-deep-inline 2000` | 8,140,468 | 8,247,162 | +1.31% / +1.29% |
| `inline-deep-spans 2000` | 10,683,288 | 10,822,226 | +1.30% / +1.27% |
| `floats-in-a-line 20000` | 287,129,626 | 290,794,637 | +1.28% / +1.28% |
| `position-absolute-in-each-relative 20000` | 405,366,310 | 410,530,565 | +1.27% / +1.27% |
| `position-nested-relative 300` | 5,525,996 | 5,596,177 | +1.27% / +1.24% |
| `boxes-deep-blocks 2000` | 9,091,558 | 9,200,171 | +1.20% / +1.15% |
| `position-fixed-deep 300` | 5,870,503 | 5,939,127 | +1.17% / +1.24% |
| `block-deep 400` | 5,969,072 | 6,036,832 | +1.14% / +1.09% |
| `grid-column-flow 5000` | 75,178,837 | 76,023,590 | +1.12% / +1.12% |
| `flex-row-many-items 2000` | 30,091,509 | 30,417,476 | +1.08% / +1.08% |
| `grid-column-flow 50000` | 714,767,626 | 722,501,822 | +1.08% / +1.08% |
| `flex-wrap-many-items 2000` | 28,833,692 | 29,137,155 | +1.05% / +1.05% |
| `boxes-contents-deep 2000` | 10,532,914 | 10,642,480 | +1.04% / +1.02% |
| `block-deep-over-limit 2000` | 9,025,967 | 9,115,988 | +1.00% / +1.00% |
| `sticky_load 100 100` | 68,972,673 | 69,655,922 | +0.99% / +0.99% |
| `inline-deep-spans 20000` | 71,343,434 | 72,022,754 | +0.95% / +0.95% |
| `floats-with-paragraphs 2000` | 45,283,797 | 45,714,992 | +0.95% / +0.95% |
| `grid-spanning-items 50000` | 2,144,030,656 | 2,164,354,234 | +0.95% / +0.95% |
| `grid-spanning-items 5000` | 219,606,891 | 221,682,268 | +0.94% / +0.94% |
| `flex-row-many-items 20000` | 265,192,799 | 267,671,618 | +0.94% / +0.94% |
| `position-nested-relative 3000` | 11,458,359 | 11,564,405 | +0.93% / +0.91% |
| `flex-wrap-many-items 20000` | 252,543,659 | 254,857,906 | +0.92% / +0.92% |
| `position-fixed-deep 3000` | 11,458,434 | 11,563,319 | +0.92% / +0.91% |
| `session_load chain 1` | 7,235,419 | 7,301,377 | +0.91% / +0.78% |
| `grid-many-grids 2000` | 144,392,463 | 145,697,258 | +0.90% / +0.91% |
| `grid-many-grids 20000` | 1,408,239,528 | 1,420,898,127 | +0.90% / +0.90% |
| `inline-pre-lines 20000` | 26,721,767 | 26,961,283 | +0.90% / +0.89% |
| `grid-nested 2000` | 234,545,617 | 236,557,761 | +0.86% / +0.86% |
| `floats-with-paragraphs 20000` | 422,497,442 | 426,077,141 | +0.85% / +0.85% |
| `grid-nested 20000` | 2,306,510,135 | 2,325,970,049 | +0.84% / +0.84% |
| `block-deep-over-limit 20000` | 44,059,588 | 44,420,117 | +0.82% / +0.81% |
| `observer_load raf 10` | 1,141,964,035 | 1,151,288,643 | +0.82% / +0.81% |
| `inline-block-in-inline 20000` | 207,092,756 | 208,783,396 | +0.82% / +0.82% |
| `select_load value 1000` | 78,990,046 | 79,612,567 | +0.79% / +0.79% |
| `boxes-deep-inline 20000` | 46,057,412 | 46,416,994 | +0.78% / +0.78% |
| `inline-pre-lines 200000` | 231,651,320 | 233,333,754 | +0.73% / +0.73% |
| `inline-block-in-inline 200000` | 2,035,280,070 | 2,049,854,402 | +0.72% / +0.72% |
| `boxes-deep-blocks 20000` | 55,534,993 | 55,915,630 | +0.69% / +0.68% |
| `preload_load font 1` | 8,385,130 | 8,441,368 | +0.67% / +0.57% |
| `grid-auto-columns-content 5000` | 73,248,000 | 73,739,694 | +0.67% / +0.67% |
| `preload_load dups 1` | 8,395,805 | 8,450,310 | +0.65% / +0.65% |
| `loader_load modules 1` | 12,427,337 | 12,507,204 | +0.64% / +0.52% |
| `inline-list 20000` | 181,628,352 | 182,726,739 | +0.60% / +0.60% |
| `inline-blocks-many 20000` | 275,912,426 | 277,575,566 | +0.60% / +0.61% |
| `grid-auto-columns-content 50000` | 696,212,975 | 700,370,000 | +0.60% / +0.60% |
| `inline-blocks-many 200000` | 2,722,761,189 | 2,738,720,887 | +0.59% / +0.59% |
| `inline-list 200000` | 1,780,449,194 | 1,790,727,652 | +0.58% / +0.58% |
| `preload_load script 1` | 9,037,585 | 9,088,672 | +0.56% / +0.65% |
| `cssom_load rules 10` | 502,161,038 | 504,989,767 | +0.56% / +0.57% |
| `xhr_load 1` | 9,675,592 | 9,728,308 | +0.55% / +0.67% |
| `text-pre-spaces 1000000` | 9,228,216 | 9,278,373 | +0.54% / +0.56% |
| `fetch_load bytes 1` | 10,724,525 | 10,782,767 | +0.54% / +0.51% |
| `block-list-items 20000` | 251,492,074 | 252,854,847 | +0.54% / +0.54% |
| `boxes-contents-deep 20000` | 69,737,983 | 70,115,218 | +0.54% / +0.54% |
| `position-relative-spans 2000` | 24,808,463 | 24,938,008 | +0.52% / +0.52% |
| `block-list-items 200000` | 2,480,751,076 | 2,493,578,838 | +0.52% / +0.52% |
| `preload_load style 1` | 9,152,062 | 9,198,554 | +0.51% / +0.69% |

## Known gaps

- Paint: images are drawn with the nearest pixel (`image-rendering: auto` too, to keep memory low). `content: url()` draws nothing. Text decorations have no shadow and no skip-ink. No SVG filters. Blending in a masked group is not isolated. A hit test ignores round corners.
- Cascade: `border` does not reset `border-image`, and `font` and `text-decoration` do not reset the new longhands. `min()` and `max()` with a percentage in a picture length give the starting value. `image-set()` and `-webkit-linear-gradient(top, ...)` are dropped. `cssRules` does not show nested rules.
- Pseudo-elements: `::selection`, `::backdrop` and `::file-selector-button` have no style. `::first-letter` draws no box. `::first-line` works only for text with the font and the color of the block. Pseudo-element rules in a shadow tree have no effect.
- Container queries: `style()`, `calc()` and `vw` in a condition are unknown. `inline-size` always means the width.
- Vertical text: the caret, the selection and `Range` rectangles are horizontal. The ellipsis, line clamp and the text of form controls are not turned.
- 3D: boxes in one 3D space paint in page order.
- Color: `color-scheme: dark` does not change the canvas or the default text color. Colors mix in sRGB only.
- Animations: none on pseudo-elements, no `element.animate()`. `accumulate` works as `add`.
- Scroll: no new snap after a layout or at load, no `scrollend`.
- SVG: no `use`, `pattern` or `textPath`.
- HTML: a modal `<dialog>` has the place of one that is not modal. A `popover` element is always visible. `bgcolor` on `body` and the old color forms (`#f60a`, `chucknorris`) give no color.
- Lines do not break after an em dash. `max-width: 0` on a table cell is ignored.
- No UA ring for `:focus-visible` (cost for each element). `hyphens: auto` has no dictionary.
- Web fonts are a separate task ([design-web-fonts.md](../design-web-fonts.md)). They cause most of the differences that are left on the compared pages.

## Not tested

- Smooth scrolling and animations in a visible window.
- test262 and WPT were not run.
