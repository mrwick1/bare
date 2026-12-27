# A handler edit that moves no box keeps the layout of the frame

Follows [a read after an edit keeps the layout](2026-12-27-layout-damage.md). That change made the reads of a script (`offsetWidth`, `getBoundingClientRect`) keep the layout. This change does the same for the frame path: `act`, scroll, click, key and paint, through bare-mcp and in a window.

## The problem

A scroll, click or key handler sets a `data-*` attribute or toggles a class that only changes a color, on one header node. Each such event laid out the page again. With 8,000 children a scroll cost 15.8 M instructions. A plain scroll costs 0.46 M.

## The cause

`Browser::refresh_once` (`browser_ui.rs`) put the element of each `Mark::Attr` in `dirty` before it knew if the style changed. The kept layout (`layout_kept`) then visits all children of each dirty ancestor. Passes over all fragments follow.

Split of the cost, before the change (`perf record`, instructions, scroll handler, 8,000 children, 60 scrolls):

- About 46%: the visit of the children by the kept layout (`Tree::kind`, `stable_child`, `block::children`, `in_closed_details`, `Children::next`, `Tree::style`, `Keep::rec`, `reuse`).
- About 35%: the passes over all fragments (`browser_geometry::walk`, `display::extents`, `scroll::areas`, `fragment::absolute`).
- The rest is hash and display list work.

Both parts go away when no box is laid out again. The second part stays for an edit that moves a box (about 1.9 k instructions for each child): not changed here.

## Design

For `Mark::Attr`, `refresh_once` puts the element in `dirty` only when one of these is true:

- The attribute is not quiet. The test is `Document::quiet_attr`, the list of the layout-damage change, now `pub`. There is no second list.
- The attribute is `id` and the document has a foreign element (SVG): an SVG reference can name the element by its `id`.
- A `content` of the styles reads attributes (`generated::reads_attrs`). It is asked once for each refresh, and only when a quiet attribute changed.

For a quiet attribute, the restyle in place already gave the nodes with a changed style. `change_of` seeds a node when its layout changed. A paint change gives `Change::Paint`: the display list is made again from the same layout. No change gives `Change::Same`. Anything that is not named lays out as before.

Rejected: a check of the old and the new text for `Mark::Text`. The mark has no old value. A `textContent` write is an unlink and a link, not a text edit. Only `nodeValue` and `data` reach `set_text`, so the gain is small. A text change stays as it was.

Paint reads attributes by itself for SVG and form controls (`crates/paint`: `svg.rs`, `display.rs`). None of these is a quiet attribute of an HTML element, so the display list needs no new trigger.

## Cost

archMachine (Ryzen 9 5900HX), shared with other builds. Release build with symbols, `perf stat -e instructions:u` on the `bare-mcp` process, 30 actions for each run, 3 runs for each cell, spread 0.0 M in each cell. Before is `478c497a` (the branch of #1480). Pages and scripts: `~/.cache/10wh/fix/frame-damage/`. Each page is N rows of 40 px and a sticky header. The handlers set `class` (color) and `data-y` on the header at each scroll, `class` and `data-c` at each click on a button, and `data-k` at each key in an input. The plain page has the same rows and no handler.

Instructions for one action, in millions:

| Rows | Action | plain | before | after | win |
|---|---|---|---|---|---|
| 100 | scroll | 0.55 | 0.89 | 0.67 | 1.3x |
| 100 | click | 0.70 | 1.03 | 0.80 | 1.3x |
| 100 | key | 0.97 | 1.59 | 1.12 | 1.4x |
| 500 | scroll | 0.22 | 1.31 | 0.37 | 3.5x |
| 500 | click | 0.42 | 1.53 | 0.58 | 2.6x |
| 500 | key | 0.70 | 2.89 | 0.98 | 3.0x |
| 2,000 | scroll | 0.26 | 4.21 | 0.57 | 7.4x |
| 2,000 | click | 0.71 | 4.71 | 1.07 | 4.4x |
| 2,000 | key | 1.00 | 9.14 | 1.77 | 5.2x |
| 8,000 | scroll | 0.46 | 15.78 | 1.33 | 11.8x |
| 8,000 | click | 1.87 | 18.47 | 4.03 | 4.6x |
| 8,000 | key | 2.22 | 35.09 | 5.94 | 5.9x |

The plain pages are the same before and after (the control). A page of 100 nodes did not get slower. The realistic row is the page of 2,000 rows: the handler costs 7.4x less for a scroll and 5x less for a key.

Measured again on main 6508ce9e7 with the list picture fix (3 runs, spread under 0.1%), thousands of instructions for one action:

| Rows | Action | main | this change | win |
|---|---|---|---|---|
| 100 | scroll / click / key | 887 / 1,036 / 1,609 | 652 / 792 / 1,117 | 1.4x / 1.3x / 1.4x |
| 2,000 | scroll / click / key | 4,175 / 4,731 / 9,113 | 559 / 989 / 1,681 | 7.5x / 4.8x / 5.4x |
| 8,000 | scroll / click / key | 15,599 / 18,413 / 34,791 | 1,320 / 3,654 / 5,481 | 11.8x / 5.0x / 6.3x |
| 2,000, no handler | scroll / click / key | 261 / 632 / 903 | 262 / 632 / 905 | same |

What is left: a color change is a paint change, so each action builds the display list again. That costs about 110 instructions for each child (hdl8000 scroll 1.33 M against plain 0.46 M; hdl500 0.37 M against 0.22 M). Hypothesis: the band search of the display list over all fragments. I did not profile it. It is not part of this change.

Wall time, an upper bound (other agents build at the same time): scroll at 8,000 rows 1.37 ms before, 0.44 ms after; click 1.6 to 0.65 ms; key 3.0 to 1.0 ms. The run under `systemd-run --scope -p CPUQuota=25%` gave the same wall times as a run without it: I could not show that the quota applied, so there is no number for an old device. Peak RSS: not measured (the change adds no data).

Not on this path: slow network, dropped connection, storage.

## Tests

`browser_frame_damage_tests.rs`, 7 tests, 1.2 s in a debug build:

- `a_kept_frame_is_what_a_new_frame_gives` and `..._for_many_seeds`: two pages get the same edits. One updates its frame in place (`Browser::refresh`). The other drops its frame before each frame (`Page::release_frame`), so it renders all from nothing. After each step they must give the same fragments, scroll areas, bars, `turns`, the element under 56 points (`Page::hit`) and the pixels (`Page::paint`). The edits are the 29 kinds of `browser_layout_damage_tests.rs` (script edits, resize, picture, clock, hover, focus, scale), a wheel turn and a Tab key. A step is sometimes two edits, so a frame sees two marks. The default test asserts that the kept page repainted at least 3 times.
- `a_kept_frame_follows_an_attribute_that_a_content_reads`: the same with `content: attr()` rules.
- `an_edit_that_moves_no_box_makes_no_layout_in_a_frame`: 8 edits make 0 layouts (and 0 or 1 repaint for a color, opacity or background). `an_edit_that_moves_a_box_makes_one_layout_in_a_frame`: 10 edits make 1. `a_page_whose_content_reads_an_attribute_makes_a_layout_in_a_frame`.
- `a_svg_edit_and_an_id_change_repaint_in_a_frame`: SVG attributes and the `id` of a gradient.

Results:

- All 7 pass. 60 seeds of 60 edits (seeds 200 to 259) pass: `FRAME_SEEDS=60 FRAME_FROM=200 FRAME_STEPS=60`.
- On the old code (the change taken out) 4 pass and the 3 tests that count work fail (`(1, 0)` where `(0, 0)` is wanted; the repaint count is 0). The 60 seeds pass there too.
- Break on purpose, 2 times. (1) Every attribute counts as quiet: the count test of the box edits fails (`lang` made 0 layouts) and the many-seeds test fails (seed 207 step 16, page height 871, new 889). The default one-seed test did not see it: only the longer run did. (2) The `content: attr()` check is left out: only `a_page_whose_content_reads_an_attribute_makes_a_layout_in_a_frame` fails. The two `content` seeds of the differential did not.
- `t` for the changed files: `browser_frame_damage_tests` 7, `browser_layout_damage_tests` 18, `browser_child_blob_tests` 3, `browser_computed_tests` 49, `browser_geometry` 1 pass.

## A list picture that arrives

Layout reads the size of a `list-style-image`. The frame path had no mark for its arrival, so the marker kept its old size until the next edit of that item. A quiet edit made this right before, by a layout that it did not need. This change takes that layout away, so the arrival must ask for its own. `Images::css_list` holds the numbers of the pictures that a `list-style-image` names. When one arrives, the next frame is made from nothing (`Page::relayout`), once for each arrival. Other CSS pictures make only the display list again, as before. `browser_frame_picture_tests.rs` compares the frame with one made from nothing, after the arrival and after a quiet edit.

## Found on the way (the old code has them too, not changed)

The random test found five differences (number 3 is fixed now) between a kept frame and a new frame. Each shows on the old code (the click and the hover one I ran on the old code; the others follow from the code and the test failures). I took each out of the random test, with a comment there.

1. **A click** (seed 203, step 10 and 11). After a pointer press and release, a flex item of `#f1` is 303 px wide in the kept frame and 168 px in a new one, and 505 pixels differ. Hypothesis: the `:hover` and `:active` state against a frame that was made for another state (`rehover` uses the frame before the update). Related to [a click keeps the layout](2026-12-27-click-layout.md).
2. **A `:hover` rule that moves a box** (`#f2:hover { flex: 3 }`, seed 211). The kept page and a new page settle on other boxes under the pointer. The test turns the three hover and active rules of its page off.
3. **A CSS picture that arrives** (`set_css_image`, a `list-style-image`). The marker of a kept frame kept its old size (7 px against 19 px). This one is fixed here, see below. Kind 24 is not run in this test.
4. **A new cascade starts an animation again.** A page that renders all from nothing shows a running animation at another value. The test sets `animation: none` and `transition: none`.
5. A field with focus: a new frame forgets the caret and the scroll of the field (`release_frame`), so 505 pixels of the field differ. The test does not compare pixels while an element has focus.

## Not tested

- test262, WPT, the public journeys and the cost rows (`cost_matrix.sh`) were not run.
- `Mark::Text`: a text set to the same value still lays out.
- A window source (`Source::Session`) with a real window: the tests use `Page` with a `Browser` source.
- Peak RSS and an old device (see above). Peak RSS is not changed by design.
- Clicks and the web font arrival are not in the random test (see the list above).
