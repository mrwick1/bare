# A change of a select logs one `Mark::Ui`, not a full page

## The problem

A change of a `<select>` made the page do the whole cascade and the whole layout again: `act select`, `selectedIndex=` and `form.reset()` cost 2 M instructions on a small page, 32 M at 6,000 nodes and 249 M at 48,000 nodes. A click costs 2 M. A script that reads `offsetHeight` after the change paid the same, and so did `checked=` with a read of the layout after it.

## The cause

`sel_commit` and `sel_reset` called `Document::touch()`. That is `revision += 1` and `mark_full()`. `take_damage` then gives `None`, `refresh_once` gives `None` and `frame_now` calls `render_all`. A read of the layout from a script (`layout_shared`) is keyed on `style_revision()`, which includes `ui_revision()`. Each `set_ui` (a `checked=`, a text value) moved that key too.

## Design

What a select can move (all read in the code):

- Selectors never read the chosen options of a select. `:checked` and `:default` of an option read the `selected` attribute and the tree only. `:valid`, `:invalid` and `:user-invalid` never match. There is no `selectedcontent` and no `base-select`.
- Layout: a select is as wide as its widest option and one line high, whatever is chosen. The chosen text matters only with `field-sizing: content`. That is the `fitted` map and `Document::refit`.
- Paint reads the chosen option at frame time.

Change:

- `Document::touch_ui(el)`: `revision += 1`, `ui_revision += 1`, `Mark::Ui { el }`. It is `set_ui` without the bits. `sel_commit` and `sel_reset` call it, then `refit(select)`. `refit` marks the select for a new layout only when it is in `fitted`.
- `sel_only` and `sel_set` call `sel_commit` only when the chosen options changed. A set to the same value moves no revision.
- `layout_shared` keys on `style_revision() - ui_revision()`. The layout does not read `ui` state. Only the cascade does, through selectors, and the cascade key (`render_key`) keeps `ui_revision` for rules that use form pseudo-classes.

Rejected: a new mark kind for the select. `Mark::Ui` already means "the host state of this element changed, the tree did not", and the damage code handles it.

Cases that still run the full pass (kept on purpose):

- A select with `field-sizing: content`: its layout is redone (`refit`). It is correct and not cheap.
- `form.reset()` with such a select in the form.
- Any change of the tree, `multiple`, `size`, `disabled` and the options: they are attribute or tree writes and take their old path.
- A page with rules on form pseudo-classes keeps the cascade of `Mark::Ui` (as for a checkbox).

With #1480 (`perf/layout-damage`, not on main when this was written): it changes the same line of `layout_shared` and moves the key to `Document::layout_revision()`. After the merge, `layout_revision` must also subtract `ui_revision`: `revision - quiet - ui_revision + animations + pictures`. Without that, a select change moves the key again. The tests of this PR fail then (layouts counted), so a bad merge shows. I merged `origin/perf/layout-damage` into a scratch branch with this change. The only conflict is that line. I took its key and added `- self.ui_revision` to `layout_revision`. On that tree the 6 tests of this file and `browser_layout_damage_tests` plus `browser_select_tests` (27) pass. The scratch branch is deleted; the resolution is a patch in `~/.cache/10wh/fix/select-change/merge-1480.patch`. Whoever merges second applies it.

## Result

Machine: archMachine, release build with symbols, `perf stat -e instructions:u` on `bare-mcp`, 3 fresh processes for each cell, 15 repeats in each run. Spread below 0.1% in each cell (the table gives the minimum). Base binary: commit `2b0c4784`, the build of the other hunters; the branch is on newer main (`9ec0fe4ec`). Pages and scripts: `~/.cache/10wh/fix/select-change/` (`kit_*.html` is the page of the report: a form with a select, then N rows).

Instructions per operation, in thousands:

| Operation | Rows | Before | After | Gain |
|---|---|---|---|---|
| `act select` | small | 2,031 | 1,264 | 1.6x |
| | 1,000 | 32,073 | 1,286 | 25x |
| | 4,000 | 125,080 | 4,324 | 29x |
| | 8,000 | 249,081 | 8,368 | 30x |
| `act select`, same value | 8,000 | 249,063 | 4,990 | 50x |
| script `selectedIndex`, then `offsetHeight` | small | 855 | 101 | 8x |
| | 1,000 | 30,321 | 717 | 42x |
| | 4,000 | 118,641 | 2,482 | 48x |
| | 8,000 | 236,390 | 4,834 | 49x |
| same value, by script | 8,000 | 236,397 | 326 | 725x |
| `checked=`, then `offsetHeight` | 1,000 | 24,968 | 717 | 35x |
| | 8,000 | 196,283 | 4,835 | 41x |
| `form.reset()` | small | 913 | 158 | 5.8x |
| | 1,000 | 31,254 | 1,620 | 19x |
| | 8,000 | 243,467 | 11,661 | 21x |

The rows that stay above 4 M at 8,000 rows still grow with the page (about 100 instructions per node for a script read, 170 for `act select`, 240 for `reset`). Hypothesis: the read of the layout checks each node for damage, and `act select` and `reset` take a snapshot or a ref pass. I did not profile them. The full cascade and layout are gone: 249 M to 8.4 M.

Wall time, 8,000 rows, `CPUQuota=25%` (old device), median of 3:

| Operation | Before | After |
|---|---|---|
| `act select` | 92.4 ms | 7.2 ms |
| script `selectedIndex` and `offsetHeight` | 106.1 ms | 0.9 ms |
| `form.reset()` | 79.2 ms | 6.0 ms |

Full speed, 8,000 rows: `act select` 19.1 to 1.9 ms; script 23.9 to 0.6 ms; reset 34.1 to 2.7 ms. Other builds ran at the same time (upper bound).

Peak RSS: not measured in this run (no change of data; the change adds no state).

## Tests

`browser_select_change_tests.rs`, 7 tests:

- `a_change_of_a_select_makes_no_layout`: 8 edits (`selectedIndex`, `value`, `options[i].selected`, a `size=3` select, `checked=`, `form.reset()`, a select inside `:has(:checked)`), each with `offsetHeight`. New layouts: 0. Old code: 8.
- `a_change_of_a_select_makes_no_render_of_the_frame`: 5 edits with a paint after each. No new render. The pixels equal a fresh page. Old code: 5 renders.
- `a_select_that_has_the_size_of_its_text_is_laid_out_again`: `field-sizing: content` follows the chosen text; an auto-width select does not.
- `a_form_state_that_a_rule_reads_moves_the_box`: rules on `:checked`, `:placeholder-shown` and `select:has(option:checked)` still move the boxes after `checked=`, a text value, `click()` and a select change. The kept page equals a fresh page that replays the edits. It guards the change of the `layout_shared` key.
- `a_change_to_the_same_value_moves_nothing`: the revision stays. Old code: it moved.
- `a_text_box_follows_its_text`: a textarea that a script grows to its `scrollHeight`, and a textarea and an input with `field-sizing: content`, equal a fresh page after each new text.
- `random_edits_look_as_a_page_that_reads_once`: 12 seeds, 16 random edits each (selectedIndex, value, selected, reset, checked, add and remove options, `selected` attribute, `multiple`, `size`, class, disabled, text of an option, text input). The kept page reads and paints after each edit. A fresh page replays the edits and reads at the end. Select state, boxes of each element and pixels must be equal. It passes on the old and on the new code.

The counting tests use a page without the `field-sizing: content` select (`plain`): a reset lays that select out again, as it must.

`t`: 5 + 7 + 9 + 67 + 9 tests pass. Also: `browser_select_tests`, `browser_controls_tests`, `browser_form_tests`, `browser_scroll_tests`, `browser_geometry_tests`, `browser_platform_gc`, `browser_selection_tests`: 103 pass, 6 ignored (as before).

## Risk: medium-low

- Every case where a select state can reach a selector or a layout input is a case that I could read in the code. The differential test agrees. Two ways it can go wrong: a new CSS feature that reads select state (`selectedcontent`, `base-select`), and a new reader of `ui_revision` that assumes it moves the layout key. Both would have to add a `Mark` or read of their own.
- `layout_shared` now ignores `ui_revision`. This also covers `checked=` and the values of text inputs. A control that changes its size with its value uses `fitted` and `refit`, which moves `revision` and marks the element. The tests cover `field-sizing: content` for a select, a textarea and an input.
- Merge with #1480: one conflict line; the resolution is tested (see above).

I could not make this LOW with all cases. The cases left on the full pass are in the list under "Design".

## Not tested

- The merge with #1480 beyond the tests named above (no measurement on the merged tree).
- The cost gate rows (`cost_matrix.sh -g`).
- Peak memory.
- A browser other than `bare-mcp` (the `bare` window).
- The base binary is older than the branch base, so a small part of the difference may come from other commits (the small page row at 1.6x shows it is not the main cause).
