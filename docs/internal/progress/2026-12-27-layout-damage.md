# A read after an edit that moves no box keeps the layout

Follows [a click keeps the layout](2026-12-27-click-layout.md). That change took the hover, active and focus state out of the key of the shared layout. This change does the same for the attributes that only the cascade reads.

## The problem

UI code changes a class, a `data-*` or `aria-*` attribute, a color or an opacity, and then reads `offsetWidth` or `getBoundingClientRect`. Each such pair laid out the whole page. A data attribute cost 29 M instructions for each edit at 4,000 rows.

## The cause

The key of `Dom::layout_shared` held `Document::style_revision`. It moves at each attribute change, so the entry never survived an edit. A restyle in place already knows the effect of an edit: it drops the shared layout when `Styles::change_of` gives `Change::Layout`.

## Design

- `Document::layout_revision` is `style_revision` without the attribute changes of `quiet_attr`: `data-*`, `aria-*`, `class`, `id`, `style`, `title`, `role` and `tabindex` of an HTML element. A counter `quiet` moves with `revision` at those changes. The cost is one name compare for each attribute change.
- The key of `layout_shared` holds both revisions. The entry (`Shared`) says which one it follows. It follows `style_revision` when a `content` of the styles has `attr(`: generated content reads the attribute in the layout, not in the style (`bare_css::generated::reads_attrs`).
- Everything else moves the key as before: a tree or text change, any other attribute, `set_ui`, an image, a container, an animation step. An unknown case lays out again.
- The list was made from each direct read of an attribute in `crates/layout` (`type`, `size`, `cols`, `rows`, `value`, `placeholder`, `checked`, `selected`, `label`, `start`, `open`, `contenteditable`, `colspan`, `rowspan`, `span`, and any name in `content: attr()`), in `crates/paint` (SVG geometry, form controls: paint does not use the shared layout) and in the box and geometry code of `crates/bare` (none). A foreign element (SVG, MathML) is never quiet. `name` and `href` are not in the list: `name` of a `slot` changes the flat tree, and `href` of a `link` changes the sheets.
- Rejected: a list of the attributes that selectors read. It needs the rule set at each attribute change, and a page with `content: attr()` still needs the old key.

## Two classifier errors that the test found

`Change` said "paint only" where layout reads the value. Both were wrong before, for a hover rule too:

- `perspective`, `perspective-origin`, `backface-visibility` and `transform-style` are read by `turns.rs`. They are not paint-only now (`rare.rs`).
- With a `::first-line` rule, a text with a color of its own gets no first-line style (`Tree::line_style`). A color change counts as a layout change then (`RuleSet::has_first_line`, `browser_computed.rs`).

## Cost

archMachine (Ryzen 9 5900HX), shared with other builds, release build with symbols, `perf stat -e instructions:u`, 3 runs for each cell. The spread is below 0.1% in each cell. Base is `2b0c4784`. A page is a list of N `li`, then 100 times (20 at 16,000) "edit row 7, read `u.offsetHeight`". Pages and scripts: `~/.cache/10wh/fix/layout-damage/`.

Instructions of the whole run, in millions:

| Edit | N | Before | After | Edit alone, before | Edit alone, after |
|---|---|---|---|---|---|
| none (build of the page) | 100 / 1,000 / 4,000 / 16,000 | 9.8 / 41.1 / 141.4 / 533.2 | same | | |
| `dataset.x` | 100 | 84.3 | 12.0 | 0.74 M | 0.02 M |
| | 1,000 | 750.9 | 46.0 | 7.10 M | 0.05 M |
| | 4,000 | 3,023.3 | 206.0 | 28.8 M | 0.65 M |
| | 16,000 | 2,837.1 | 583.2 | 115 M | 2.5 M |
| `aria-selected` | 4,000 | 3,023.4 | 206.3 | 28.8 M | 0.65 M |
| `className` with no rule | 4,000 | 3,023.2 | 205.8 | 28.8 M | 0.64 M |
| `style.color` | 4,000 | 3,026.1 | 209.0 | 28.8 M | 0.68 M |
| `style.opacity` | 4,000 | 3,026.2 | 208.9 | 28.8 M | 0.67 M |
| `style.width` (moves a box) | 4,000 | 3,026.3 | 3,026.7 | same | same |
| text edit | 4,000 | 2,960.1 | 2,960.3 | same | same |
| `width` attribute | 4,000 | 3,023.4 | 3,023.6 | same | same |

The rows `aria-selected`, `className`, `color` and `opacity` at 100, 1,000 and 16,000 rows are in `base.txt` and `new.txt`: the ratio is the same as for `dataset.x` (7.1x, 16.4x and 4.9x for the whole run at 100, 1,000 and 16,000; 14.7x at 4,000).

The realistic row is 4,000 rows: **each edit is 44x cheaper (28.8 M to 0.65 M), the whole run 14.7x**. At 1,000 rows each edit is 145x cheaper. The rows that move a box (width, text, `width` attribute of an image) did not change: +0.01% at most. A small page did not get slower (100 rows, `none`: 9.8 M on both sides).

The 0.65 M that is left at 4,000 rows grows with the rows (0.05 M at 1,000). Hypothesis: it is the walk `chains(&doc)` of the restyle in place, which is not part of this change.

Peak RSS: 19 to 27 MB on both sides, within 1 MB.

Wall time at `CPUQuota=25%` (an old device), 3 runs, seconds:

| Page | Before | After |
|---|---|---|
| `dataset.x`, 4,000 rows | 2.03 / 2.07 / 2.01 | 0.17 / 0.17 / 0.14 |
| `dataset.x`, 16,000 rows | 2.09 / 2.12 / 2.09 | 0.48 / 0.47 / 0.40 |
| `style.width`, 4,000 rows | 2.16 / 2.05 / 2.31 | 1.72 / 1.01 / 1.09 |
| `style.width`, 16,000 rows | 2.02 / 1.85 / 1.97 | 1.91 / 1.50 / 1.98 |

Other agents built at the same time, so the wall times are an upper bound. The width rows have the same instruction count on both sides: the spread is noise.

Not on this path: slow network, dropped connection, storage.

Cost gate, `cost_matrix.sh -g 'geometry_load|style_load|scroll_load|cssom_load|attr_load'`, 28 rows, `2b0c4784` against this change, minimum of 3 runs, glibc: **no row is over +0.5%**. The largest are `attr_load react 10` +0.31%, `attr_load react 1` +0.29%, `attr_load churn 10` +0.19% and `attr_load live 10` +0.17%. Mean +0.06%. Cause (hypothesis): the name compare of `quiet_attr` at each attribute change. The jemalloc runs are skipped by the script because no row is over the limit under glibc.

## Tests

`browser_layout_damage_tests.rs`, 9 tests, about 6 s together:

- Random differential test, fixed seeds (3 pages of 40 edits, and 2 of 30 edits with `content: attr()`), 13 kinds of edit on a page with block, inline, flex, grid, table, absolute, sticky, transform, `:has`, sibling and attribute selectors, `::first-line`, counters, container queries, custom properties, inputs, details, a select, a textarea, an image, inline SVG. After each edit it compares the rect, offsets and scroll sizes of each element and `elementFromPoint` on a grid, from the kept layout and after `geometry.shared` is dropped.
- Two directed tests of the same kind: 25 edits that layout reads in a hidden way (found the `::first-line` error), and 21 edits of the attributes that layout reads by itself.
- A test that counts layouts: 0 for data, aria, a class with no rule, `title`, `role`, `tabindex`, `id`, color, opacity and a custom property; 1 for width, height, text, insert, remove, a class with a size rule, `hidden`, `lang`, `dir`, transform, display, perspective, perspective-origin, backface-visibility, the `width` attribute of an image, and a data attribute on a page whose `content` reads it.
- I broke the key on purpose once (`quiet_attr` gave true for each name). The differential test failed (`details` with `open`: height 671 kept, 717 new), and the count test failed (`lang`). Then I put it back.
- Run on the old sources (`2b0c4784`): 7 of 9 tests pass, as the brief asks (the old key never keeps a stale layout). The two tests that count layouts fail there (1 layout and 40 layouts, now 0). The error of `::first-line` and of `perspective` is in the old code for a hover rule too: I did not test that.
- `t` ran `browser_layout_damage_tests`, `browser_computed_tests`, `browser_geometry`, `browser_scroll_tests`, `browser_child_blob_tests`, `browser_click_layout_tests` and `browser_css_five_tests` (all pass), and the tests of `bare-css` (`rare_tests`, `generated_tests`, `index_tests`, `has_names_tests`, `matching_chain_tests`) and `bare-html` (`dom::`, `html5lib_tests`).

## Not tested

- test262, WPT and the public journeys were not run.
- The window path (`browser_ui.rs`) was not changed. It has its own key and "kept" layout and uses the same `Change`: the two fixes above apply to it too, but I did not test them there.
- The jemalloc runs of the cost rows.
- Web fonts and images that arrive: their change moves `revision` (not quiet), but I did not test the arrival of a font.
- A running animation still moves the key at each step (`animations` is in `layout_revision`), as before.

## Seen on the way, not changed

- Layout does not use `opacity` of an inline box for the fragments of the shared layout: an inline box with no paint has no fragment (`inline_box`, `culled`), and `opacity < 1` gives it one. `Change` says paint-only. No read shows it (the rects of an inline box use a layout that keeps every box), so I left it. Same for `box-shadow`, `outline`, `filter` and `clip-path` on an inline box (`decorated`).
- The restyle in place still walks all elements for each edit (`chains`, hypothesis for the 0.65 M).
