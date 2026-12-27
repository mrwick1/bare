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

## Classifier errors that the tests found

`Change` said "paint only" where layout reads the value. Both were wrong before, for a hover rule too:

- `perspective`, `perspective-origin`, `backface-visibility` and `transform-style` are read by `turns.rs`. They are not paint-only now (`rare.rs`).
- With a `::first-line` rule, a text with a color of its own gets no first-line style (`Tree::line_style`). A color change counts as a layout change then (`RuleSet::has_first_line`, `browser_computed.rs`).
- Round 2, found by reading the classifier (`rare::paint_only`, `Change::paint_only`), then proved by a test that failed first:
  - `list-style-image: url()` gave a marker its size, but `Document::set_css_image` moved no revision. A picture that arrives later left a stale size in the shared layout (the text after an `inside` marker did not move when a 40 px picture arrived). This bug is older than this change. `set_css_image` now moves `layout_revision` (counter `pictures`).
  - A picture property that has no entry in `SPECS` was "paint only" by default. That is an open rule, and `content` fell under it, though `boxes.rs` and `flex.rs` read it. The rule is closed now: `rare::paint_only` names the picture properties that are paint-only (background size, position and repeat, mask size, position and repeat, `backdrop-filter`, `box-shadow`, `isolation`, `stroke-dasharray`, `stroke-dashoffset`), and any other without a `paint` flag lays out again.
  - An inline box with no paint has no fragment (`inline_box`, `culled`). Opacity below 1, and `box-shadow`, `outline`, `background-image`, `mask-image`, `filter`, `backdrop-filter`, `clip-path`, `mix-blend-mode`, `isolation` and `anchor-name`, give it one. On a `display: inline` element a change of these now lays out (`Change::paint_only`, `pictures_differ`). I could not make a read show the old behaviour, so the test counts layouts.
    Only a property that comes or goes counts: one gradient or shadow in place of another stays a paint change (`gradient_tests`).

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

## Each input of layout

The shared layout (`Dom::layout_shared`, `browser_scroll.rs:417`) is kept while its key is the same. The key holds the address of the styles, `style_revision`, `layout_revision`, `text_revision`, the length of the document, the viewport and the web font generation and version (`browser_scroll.rs:423`). A restyle in place keeps the address of the styles, and drops the layout when `change_of` says a layout change (`browser_computed.rs:998-1000`). A full cascade gives new styles, and drops the layout (`browser_computed.rs:1014`).

| Input | How a change reaches the key | Test |
|---|---|---|
| Attribute that a selector reads, `class`, `id`, `style`, `data-*`, `aria-*`, `title`, `role`, `tabindex` | `set_attr_atom` (`dom.rs:2464`) and `remove_attr_atom` (`dom.rs:2510`) move `revision` and `quiet`: not `layout_revision`. The restyle in place gives the effect (`change_of`) | `E` kinds 0 to 5, 10 to 12; group table |
| Any other attribute (`type`, `size`, `value`, `rows`, `cols`, `open`, `start`, `colspan`, `rowspan`, `label`, `width`, `height`, `hidden`, `dir`, `lang`, `slot`, `name`, `href`, `contenteditable`) | same lines, `quiet` stays: `layout_revision` moves | `a_kept_layout_after_an_attribute_that_layout_reads`, kind 6 |
| A foreign element (SVG, MathML) | `quiet_attr` is false (`dom.rs:1059`) | `a_kept_layout_after_an_attribute_that_layout_reads` (`sv1`, `rc1`) |
| `attr()` in `content` | the entry follows `style_revision` (`generated::reads_attrs`, `browser_scroll.rs:435`) | `a_kept_layout_follows_an_attribute_that_a_content_reads`, `a_page_whose_content_reads_an_attribute_makes_a_layout_for_it` |
| Presentational attributes, inline `style`, `cssText` | as the first row (inline `style` is quiet, its effect is in the cascade) | kinds 4, 11 |
| Tree: insert, remove, move | `dom.rs:2050, 2082, 2133, 2159, 2177` move `revision` | kinds 8, 9 |
| Text | `set_text` (`dom.rs:2613`), `insert_text` (`dom.rs:2703`) move `text_revision` | kind 7 |
| Form values, checked, selected, disabled, indeterminate | `set_ui` (`dom.rs:1196`) and the attributes; `:checked` and `:disabled` rules go through the restyle | kind 14 |
| `details` open, dialog, popover | the attribute `open` or `set_ui`; the top layer is in the layout itself | kind 15 |
| Images that load | `set_image` (`dom.rs:1209`) moves `revision`; `refit` (`dom.rs:1233`) too | kind 23 (host) |
| CSS pictures that load (`list-style-image`) | `set_css_image` moves `pictures` (`dom.rs:1313`), part of `layout_revision` | `a_list_picture_that_arrives_moves_the_text_after_its_marker`, kind 24 |
| Web fonts that load late | `web::generation` and `web::version` are in the key | `fonts_page_tests`: `a_script_reads_the_new_size_after_a_face_loads` (not in the differential) |
| Viewport, `@media`, `vw` | the viewport is in the key, and the plan of sheets has it | kind 22 (host resize) |
| Zoom and device pixel ratio | `Page::scale` reaches the painter only for a `Browser` source: no layout input there | kind 28; the `Session` source is not tested |
| `:hover`, `:active`, `:focus` | `UserState::revision` is in the key of the cascade (`browser_computed.rs:913`); the restyle in place gives the effect | kinds 13, 26, 27; `a_kept_layout_after_a_state_of_the_user` |
| Container queries | `set_containers` (`dom.rs:1285`) moves `revision` | kind 22 (`cq3` is 60vw wide, with a `@container` rule on `cq4`) |
| Shadow roots, slots | `attach_shadow` (`dom.rs:1699`) moves `revision`; `slot` and `name` are not quiet | kind 17 |
| `iframe` | its box is the box of the element: attributes and cascade as above. The inner document has its own layout | kind 19 |
| Scrollbars, scroll offsets | bars come from the layout (in `Lay`). Offsets are read live, not part of the key | kind 16 |
| CSSOM: `insertRule`, `deleteRule`, `rule.style`, `<style>` text, `adoptedStyleSheets`, `media`, `disabled` | a sheet change makes a new plan and a full cascade: new styles, the layout is dropped | kind 18 |
| `:target` | `location.hash` is a state of the document; it goes through the restyle | kind 20 |
| `lang`, `dir`, root class, custom property on the root | attributes (first rows) or the cascade | kind 21 |
| Animations and transitions | `set_animated` (`dom.rs:1254`) moves `animations`, in both revisions | kinds 2, 3 (`an`, `tr` classes), kind 25 (the clock) |
| `::before`, `::after` | `generated::sync` runs in the layout; a class that adds one is an attribute that moves the cascade | classes `ba`, `bb`, `bc` |
| `touch`, `set_custom_state`, `set_states`, `animation_ended` | `revision` (`dom.rs:1071, 1113, 1157, 1187`) | not scripted: no page test |

Closed rule: `layout_revision` is `revision` minus the quiet attribute edits. Only the named attributes of HTML elements are quiet. A style change keeps the layout only when `change_of` says "same" or "paint" for the changed styles, and a property is "paint" only when it is named in `Change::paint_only` or flagged in `SPECS`. Anything else lays out again.

What a closed rule costs: an edit of an inline box that gets a paint (opacity below 1, `box-shadow`, `outline`, `filter` and the like on a `display: inline` element) makes one layout. A CSS picture that arrives makes one layout for the next read (a page with many background pictures and a script that reads a size after each makes one layout for each picture, as before this change). A property that is new and has no flag makes a layout.

## Tests

`browser_layout_damage_tests.rs`, 18 tests, 26 s together in a debug build (the longest is 20 s):

- `a_kept_layout_is_what_a_new_layout_gives`: one seed, 29 edits, one of each of 29 kinds in turn. Two pages get the same edits from a script or from the host (resize, a picture, the clock, the pointer, a press, the scale). One keeps its layout and its cascade. The other forgets both before each edit and each read (`Dom::forget_reads`). After each edit it reads, for each element, the rect, the offsets, the scroll sizes and the client width (and `getComputedStyle` width and height for one in 6), then `elementFromPoint` on a grid of 28 points, the document sizes, the scroll position and the sizes that `ResizeObserver` and `IntersectionObserver` gave. The two must be the same. The test fails when the kept page restyled in place fewer than 8 times: the page must reach the path that this change is about.
- `a_kept_layout_after_a_property_of_each_group`: 75 properties of the groups of box, line, flex, grid, table, scroller, transform and paint, each on a block with text and on a box of another kind, set and taken away, with a read from each layout.
- `a_kept_layout_after_a_property_of_a_seed`: 12 properties and 3 values at random.
- Directed: attributes that layout reads (21 edits), edits that layout reads in a hidden way (25, with and without a `::first-line` rule), edits of the user state, two with `content: attr()`, and the layout counts (0 for 7 edits that move nothing and 14 paint properties of a block, 1 for 14 edits that move a box and for 8 paints of an inline box).
- Two tests that run longer when the environment says so: `DAMAGE_SEEDS`, `DAMAGE_FROM` and `DAMAGE_STEPS` for the seeds, `DAMAGE_SWEEP=all` for every property. `DAMAGE_OUT` names a file for the counts.

What the tests found, and how I know they can find it:

- Failed first, on the old sources: the marker picture, the inline paint (count 0, 1 wanted).
- Break on purpose, 3 times. `quiet_attr` true for each name (round 1): differential and count tests failed. `width` marked paint-only: the group table, the user-state test and the count test fail now (`width: 37px on 5`, kept height 860, new 1040). Before I moved the `::first-line` rule and `:has()` out of the base page, the same break passed the group table: a `::first-line` rule makes every style change drop the layout, and a `:has()` that is not a subject makes every class change a full cascade, so the page never took the path. The page keeps both rules now only in the even seeds of the long run, and the default test asserts that the kept page restyled in place.
- The sweep must edit one box at a time: an edit of 22 boxes makes a full cascade (0 restyles in place for 72 edits), so it kept no layout.
- Two pages that start their virtual clock at their birth time show a running animation at other values (11.265625 and 11.28125 in a `ResizeObserver`, seen in a run of 100 seeds and not in a run of the one seed alone). Not a bug of the cache. Both pages start at 100,000 ms now, and the reads are compared exactly.

Runs by hand, release test build, archMachine, final tests:

- Full sweep (before the clock fix, which the sweep does not use): 293 properties, 6 values each, on 5 boxes each, set and taken away: 17,580 edits, each with a read from the kept layout and from a new one. No difference. A first run, with the 22-box edit, did 8,204 edits, but it did not reach the restyle in place (see above).
- Random edits: 300 seeds of 58 edits (seeds 2000 to 2099 and 3000 to 3199), 17,400 edits of the 29 kinds. The kept pages restyled in place 28,679 times (5,982 and 22,697). No difference. An earlier run of 100 seeds (1000 to 1099, 5,773 edits) passed with the observer sizes compared to 1 px; I did not count it.
- The slow part is the reference: each step reads twice, and the page that forgets makes the whole cascade and layout again. About 21 ms for each edit in a release build, 90 s for 100 seeds. Hypothesis: I did not profile it.

Runs of `t` that cover the changed files: all pass. `bare`: `browser_layout_damage_tests` 18, `browser_child_blob_tests` 3, `browser_computed_tests` 49, `browser_geometry` 1, `browser_scroll_tests` 7. `bare-css` and `bare-html`: `rare_tests` 6, `cascade::` 97, `dom::` 67, `values_translate_calc_tests::` 2, `transform_origin_tests::`.

## Numbers

Round 2 changes `differ`, `Shared::is` and `layout_revision`, so I measured again. Release build with symbols, archMachine, 3 runs per cell, spread 0.0 to 0.4 M. Pages and script: the same as in round 1. Instructions in millions, whole run of 100 edits and reads.

| Rows | Edit | base | round 1 | round 2 |
|---|---|---|---|---|
| 4,000 | none | 141.4 | 141.5 | 141.9 |
| 4,000 | data | 3023.3 | 206.0 | 206.5 |
| 4,000 | aria | 3023.4 | 206.3 | 206.7 |
| 4,000 | color | 3026.1 | 209.0 | 209.4 |
| 4,000 | opacity | 3026.2 | 208.9 | 209.4 |
| 4,000 | width | 3026.3 | 3026.7 | 3040.0 |
| 4,000 | text | 2960.1 | 2960.3 | 2973.3 |
| 16,000 | data | 2837.1 | 583.2 | 584.6 |
| 16,000 | width | 2838.3 | 2838.7 | 2849.8 |

The win stays: an edit that moves no box costs the same as in round 1 (+0.2 %). An edit that moves a box costs +0.4 % more than base (+13 M of 3,026 M at 4,000 rows). Hypothesis: the larger `differ` (the inline test and the closed list). I did not profile it. The full table of 36 cells is in `~/.cache/10wh/fix/layout-damage/r2/new2.txt`. The cost rows of `cost_matrix.sh` did not run again after round 2.

## After the merge with main `36c58101`

Same pages, main `36c58101` against this branch, 3 runs for each cell, spread up to 0.4 M. Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Instructions in millions:

| Rows | Edit | main | this branch |
|---|---|---|---|
| 100 | data | 82.8 | 12.0 |
| 1,000 | data | 736.3 | 45.6 |
| 4,000 | data | 2,964.1 | 205.2 |
| 4,000 | aria | 2,964.2 | 205.2 |
| 4,000 | class with no rule | 2,964.0 | 204.7 |
| 4,000 | color | 2,966.9 | 208.3 |
| 4,000 | opacity | 2,966.9 | 207.7 |
| 4,000 | width | 2,967.2 | 2,967.7 |
| 1,000 | text | 732.9 | 733.0 |
| 4,000 | none | 140.3 | 140.4 |

The +0.4% on a width edit from round 2 is not there: it is +0.02%.

Tests on the merged branch: `bare-css` 415, `bare-html` 205, `browser_layout_damage_tests` 18, and 228 tests of the computed styles, geometry, scroll, fonts, child, window and resize modules pass. 12 new random seeds (70000 and 71000 up, 300 edits, 185 restyles in place) give no difference.

## Not tested

- test262, WPT and the public journeys were not run.
- The window path (`browser_ui.rs`) has its own key and the same `Change`: the fixes above apply to it too, but I tested it only through the user-state test of the `Page`.
- The jemalloc runs of the cost rows, and a new run of the cost rows after round 2.
- A web font that arrives is not in the random test: `fonts_page_tests` has it.
- Zoom and scale of a `Session` source (a page in a window).
- `touch`, custom element states and `set_states` are not reached by a script in the test page.
- A running animation still moves the key at each step (`animations` is in `layout_revision`), as before.

## Seen on the way, not changed

- The restyle in place still walks all elements for each edit (`chains`, hypothesis for the 0.65 M).
- `getComputedStyle` of an element with a percent padding or margin as a grid item throws `NotSupportedError` ("the grid area is not kept") from the read. The sweep reads through `try/catch` for that reason.
- A page with many live animations stops with `Limit(Host("motion-live"))` during a read: the random test ends that seed there (27 edits of 5,800 in one run).
