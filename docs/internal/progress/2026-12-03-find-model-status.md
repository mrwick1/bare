# Find: match status from the model probabilities

Date: 2026-12-03. Earlier step: `2026-12-03-find-ranker-port.md` (#1275).

## Why

With `BARE_FIND_RANKER=model`, the scores of a ranked find are probabilities in 0 to 1. The status rule of the weights
(`ranktext::status`) needs a lead of 0.5 and word overlap by name. With probabilities it gave `ambiguous` or `insufficient_evidence`
for most finds, also for a clear pick ("log into my account" gave `insufficient_evidence` at 0.95).

## What changed

- `findrank::status`: `supported` when the top probability is at least 0.86 and leads the second by at least 0.5;
  `insufficient_evidence` below 0.05; else `ambiguous`.
- `snap::match_info` uses it when the model ran. The candidates of an `ambiguous` reply are the top two and those within 0.5 of the
  top. Without the variable, nothing changes.

## How the thresholds were set

Out-of-fold probabilities: 5 folds by site; the projection and the regression of each fold never saw its sites. Cases: all 3,963
corpus finds (present, absent near, absent pool; dev and held out) and 3,897 intent-style finds. The rule status of each case is from
the same replay. The gate: no more `supported` errors than the rule on each set, then the most `supported` right picks.

| Set | Rule: supported right / wrong | Model: supported right / wrong |
| --- | --- | --- |
| Corpus (3,963) | 745 / 72 | 1,143 / 67 |
| Intent (3,897) | 350 / 96 | 568 / 28 |

On the 2,345 present corpus cases, recall of `supported` goes from 31.8% to 48.7% (+16.9 points).

`insufficient_evidence` at a top probability below 0.05 covers 147 finds, 6 with a right top pick (4%). The rule marks 1,200 finds
`insufficient_evidence`, 45 with a right top pick (3.75%). Many absent targets now get `ambiguous` with candidates instead.

## Checks

- `crates/mcp/tests/find_model_status_tests.rs`: with the model, "log into my account" is `supported`; a query for a control the page
  lacks is not `supported`. The first test failed before the change (`insufficient_evidence`).

## Not tested

- The statuses of the Rust build on the replay. The thresholds come from out-of-fold Python probabilities; the shipped model is fit on
  all data, so its probabilities on these cases are higher than out of fold.
- Windows.
