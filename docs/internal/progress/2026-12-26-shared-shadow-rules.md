# Package A: equal shadow trees share one rule tree

Branch `feat/shared-shadow-rules`. Base: `fc24c0f6` (main). Machine: this PC (Linux 7.3, perf `instructions:u`, `kernel.perf_event_paranoid` set to 1 for the runs, then restored to 4). Release builds, `cost_matrix.sh -j2`, 3 runs for each row (minimum).

## What changed

- `Plan` shares equal sheet texts (`Rc<str>`). `sources_capped` counts equal texts once in `max_sources` and `max_bytes`. A new cap `max_occurrences` counts all repeats. Both make a key only on a page with shadow trees. The key is the length and 16 words of the text (`text_key`), and equal keys compare the full text.
- `cascade_inner` builds one rule tree for each distinct ordered list of `(layer, text)`. Other trees with the same list call `RuleSet::share_scope` and add nothing. A tree with a retained CSSOM input stays private.
- Each shadow tree has its own layer names (`layer_by_name` has the tree in its key). Sibling trees may order the same names in different ways.
- A sheet that a cap drops is counted in `ComputedStats::dropped_sheets`.
- New trees at the end of the list of sheets are added to the rules of the last build. A tree that had sheets and gets one more starts a new build. The cost is then the number of distinct lists.
- A `<link>` with the same `href` in many trees counts once in the caps.
- `set_pending_sheets` with the same value, and `adoptedStyleSheets` set to the list that is there, make no new plan. The loader set the flag after each pass, so each frame of Reddit planned all sheets again.

## Not done

- One build key for each scope (an edit in one tree keeps the compiled rules of the others). Today one change in any tree builds the distinct lists again.
- Order between trees that share comes from the tree that holds the rules. No test found a case where this differs from Chrome.
- `sources_capped` still copies the text of each occurrence (freed at the end of `plan`). Hypothesis: a transient peak of occurrences times bytes.

## Shadow micro cases (`examples/shadow_load`, 100 trees, 4,000 selectors each)

| Case | Base | New instructions | New peak RSS |
| --- | --- | --- | --- |
| 100 trees, one `<style>` | `computed-rules` (7,542 M, 780 MB in the plan) | 236.7 M | 28.5 MB |
| 100 trees, one adopted sheet | `computed-rules` (4,397 M, 461 MB in the plan) | 152.0 M | 28.7 MB |
| 100 trees, 2 or 3 sheets, some share only the first | `computed-rules` | 254.6 M | 28.6 MB |
| 100 trees, 4 different small sheets | 24.6 M | 22.6 M | 15.7 MB |

Peak RSS: 3 runs, spread under 0.3 MB. Instructions: minimum of 3. Distinct rules: about 4,000 for the first three cases (before: 100 times 4,000, over the cap of 262,144).

## Cost rows (style groups, `cost_matrix.sh -g 'style_load|sheets_load|cssom_load|preload_load style'`, 24 rows)

No row without shadow trees is over +0.5% under both allocators, except one:

| Row | Base | New | Change (glibc / jemalloc) |
| --- | --- | --- | --- |
| `sheets_load dynamic 10` | 37,397,367 | 37,683,307 | +0.77% / +0.80% |
| `cssom_load computed 1` | 267,679,355 | 268,626,731 | +0.35% (jemalloc not run) |
| `cssom_load computed 10` | 2,563,602,220 | 2,573,192,583 | +0.37% (jemalloc not run) |

Mean change: glibc +0.063%. The first run had 3 rows over (+11.9%, +2.2%, +1.3%): hashing on pages without shadow trees. A fix removed that. Over the rule (rapid mode): `sheets_load dynamic 10`. Hypothesis: more fields in `Plan`, and a tuple return of `sources_capped`, on each of the 50 plans. Not bisected. Fix PR needed.

## Tests

- `browser_shared_shadow_tests.rs`: the cases of `browser_shared_shadow_cases.js` ran in Chrome 159 (headless, `--dump-dom`, own profile). `:host`, `::slotted()`, `::part()` through nested trees, `!important`, `revert-layer`, `A-B-A`, opposite layer order, the caps, the stats, and 20 random pages (fixed seeds, about 5 s) that compare shared and private trees.
- Failing before: the two cap tests and the layer order of sibling trees. All pass now.
- Ignored: `property_in_a_shadow_sheet_is_not_registered`. Chrome ignores `@property` in a shadow sheet. Bare registers it for the page. Not part of this design.
- test262: not run (no change to JS).

## Live check: `https://www.reddit.com/r/mcp/` (`bare-drive --profile-mode memory`)

It passes `computed-rules` and shows posts. One run for each row, profiling build, process CPU about 28 s after the start. The page is live, so the numbers are not exact.

| Build | CPU |
| --- | --- |
| Full hash of each text in each plan | 28.6 s (86% in the hash) |
| `text_key` | 25.5 s (58% in compare and copy) |
| `text_key`, no plan without a change, and main with the idle fix (#1440) | 5.9 s |

The effect of #1440 alone was not measured. A wait for more than 3 `shreddit-post` elements still ends at 60 s. The console shows `dispatch of a composed event across a shadow root` (package H). Hypothesis: that stops the feed. Not fixed here.

The micro cases and the cost rows above are from before `text_key` and the merge of main. They were not run again.
