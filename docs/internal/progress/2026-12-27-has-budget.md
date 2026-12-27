# `:has()` is charged by the work that it does

## Problem
`document.querySelectorAll('div:has(> a[href])')` ended the page script ("Steps budget ended the inline script") on a list of 1,000
rows. `closest('div:has(> a)')` and `matches` ended it too, from about 500 calls. Chrome needs about 1 ms. The cause is in the bound, not in the work.

## Cause
`chain_work` (`browser_dom.rs`) charged `doc.len() x work(argument)` for each `:has()`, and it charged that for each candidate of
`querySelectorAll` and for each `matches` or `closest` step. That is a bound of the worst case: N rows cost N x N steps. The real work of
`div:has(> a)` is a few steps for each row. A second gap: `subject_matches` runs the `:has()` of the last compound before the charge, and it
charged nothing for a candidate that did not match. A flat list of 30,000 `div:has(~ .none)` ran 450 M visits and no budget ended it.

## Design
- The matcher counts what it does (`bare_css::matching`, `HasMeter`): one step for each element that a `:has()` search pushes or tests, and one
  step for each compound test inside an argument (`walk::<true>`, the copy that only `:not()`/`:is()` arguments and `:has()` use. The hot
  copy `walk::<false>` has no counter). The counter is a thread-local `Cell`; it counts only inside a `:has()`.
- The host starts a meter before each candidate (`query_s`) and before each `matches` call (`match_here`), with the steps that the script
  still has (`Engine::steps_left`, new, default `u64::MAX`; Vex reads `fuel`). It charges the count when the candidate is done.
- A search that passes the limit gives up with `false`; the host then fails the charge, so one call ends at the budget plus one
  walk of the compound, not after the whole quadratic run. The cascade sets no limit, so style never stops.
- `chain_work` no longer multiplies by `doc.len()` for `:has()`. The static bound of the rest stays.
- Cheaper search (small and safe): an argument of one compound reads only what its combinator names. `> x`: the children. `+ x`: the next
  element. `~ x`: the later siblings. Before, each `:has()` walked the whole subtree. A search stops at its first hit, as before.
  A query with one compound no longer runs `matches` after `subject_matches` (it was the same test, so the `:has()` ran twice).
- Rejected: a cache of `:has()` results by element and revision. It needs invalidation on each mutation, and it is not needed: the
  real work is already small.

## Measurements
Machine: archMachine (Ryzen 9 5900HX), shared with other builds. `perf stat -e instructions:u`, 3 runs, spread under 0.1% (instructions are exact). Page: N rows
`<div class=r><a href=x>t</a></div>`, one script call. Whole process, so the page load is in every number. ABORT: the script ended by the budget, no result.
Script `~/.cache/10wh/fix/has-motion/m.sh`, pages in `pages/`.

| rows | `qSA('div:has(> a[href])')` old | new | `closest` x N old | new | `matches` x N old | new | control `qSA('div > a[href]')` old | new |
|---|---|---|---|---|---|---|---|---|
| 200 | 8.8 M | 8.7 M | 10.1 M | 10.1 M | 9.5 M | 9.5 M | 9.2 M | 9.2 M |
| 600 | 11.6 M ABORT | 13.9 M | 15.6 M ABORT | 17.8 M | 15.2 M ABORT | 16.0 M | 15.3 M | 15.3 M |
| 1,000 | 14.2 M ABORT | 18.2 M | 20.0 M ABORT | 24.4 M | 18.5 M ABORT | 21.7 M | 20.3 M | 20.4 M |
| 3,000 | 28.1 M ABORT | 39.6 M | 42.6 M ABORT | 57.0 M | 37.5 M ABORT | 49.7 M | 45.1 M | 45.2 M |
| 10,000 | 77.7 M ABORT | 114.6 M | 123.6 M ABORT | 171.8 M | 106.5 M ABORT | 148.3 M | 132.3 M | 132.8 M |

The old numbers of an ABORT row are the work done until the script ended. New wall time at 10,000 rows: 0.02 to 0.05 s (old with 25% CPU: 0.07 s aborted; new 0.13 s with a full result).
A second measurement of `qSA` (3 runs, without `/usr/bin/time` in the count): 1,000 rows 12.0 M (ended) and 16.0 M, 10,000 rows 75.5 M (ended) and 112.4 M.
Other pages (old to new): ordinary page of 1,500 list items 81.2 M to 81.3 M (+0.1%); a stylesheet with four `:has()` rules on 3,000 rows and 5 restyles
16,844 M to 4,976 M (the cascade also gains from the narrower search). Plain `qSA` control: +0.4% at 10,000 rows, +0.1% at 1,000 (hypothesis: code
layout of `query_s`; the change adds only one `bool` test for a selector without `:has()`).

## Tests (`browser_has_work_tests.rs`)
- 1,000 and 5,000 rows give the right count (`>`, descendant, no match); `closest` and `matches` on both; `Browser::query_all` (the agent locators) on 5,000 rows.
- 18 selectors on 5 generated trees against a plain-JS oracle: `qSA`, `matches` on each element, `closest`. Includes `:not(:has())`, `:is()`, nested
  `:has()`, `:has(:not())`, `+`, `~`, `>`, chains. The same test passes on the old code with no budget (the answers did not change).
- A really quadratic `:has()` ends by the budget: 6,000 flat siblings with a script loop; 30,000 siblings in one `qSA`, one `querySelector` and one `matches`
  (each over the budget by itself); 400 nested divs with `:has(:has(:has(.none)))`. Each in under 20 s; they end in well under 2 s.
- Old code: the first, second, third and last-but-one groups fail as expected (they ended by the old bound); the oracle test passes.

## Not tested
`:has()` inside shadow trees for the new counter; `:has()` in the cascade with `@container`; the agent locators on a page that has `:has()` in a shadow tree.
The wall time of the old device is only from a CPU quota of 25%. Cost matrix rows of the css crate were not run (the task named none).

## Noticed, not changed
`match_work` still charges a bound for chains with later-sibling combinators (`a ~ b`): `doc.len()` for each match. That is the same kind of
over-charge: `li ~ li` on 1,000 items. Not part of this fix.
