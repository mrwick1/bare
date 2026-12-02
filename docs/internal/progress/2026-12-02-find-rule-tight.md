# Find rule, tighter `supported`

Date: 2026-12-02. Platform: Linux x86-64 only. Debug build. Windows is not run. Part 1: `2026-12-02-find-rule-errors.md`.

The release gate uses real cases, not fixtures. These fixture numbers show direction only.

## Change

`ranktext::status()` now takes the coverage of the top match: the part of the query words that its role, name and context have together.
A unique winner is `supported` only when it leads by `EPSILON` and has either coverage 1, or coverage of 0.75 or more with a margin of
0.75 or more. A single candidate needs coverage 1. Else it is `ambiguous`. `insufficient_evidence` and the tie rule do not change.

## Variants

Chosen on the 30 development families and the 24-case set only. `tools/bench/ranking/find_rule_variants.py` scores them from the features
of the rule before this change. The held-out families were scored once, after the choice, with the shipped rule.
The limit was: recall of correct winners drops by at most 2 points, on dev and on the 24 cases.

| variant | dev errors | dev correct `supported` | dev recall | dev `ambiguous` | 24-case recall | meets limit |
|---|---:|---:|---:|---:|---:|---|
| V0 current rule | 209 | 329 | 73.1% | 152 | 100% | baseline |
| V1 coverage = 1 | 89 | 329 | 73.1% | 272 | 77.8% | no: loses 4 of the 24 |
| V2 coverage = 1, or coverage >= 0.75 and margin >= 0.75, not single | 100 | 329 | 73.1% | 261 | 100% | yes, chosen |
| V3 coverage >= 0.75, any margin | 116 | 329 | 73.1% | 245 | 100% | yes |
| V4 coverage = 1, or coverage >= 2/3 and margin >= 0.75, not single | 132 | 329 | 73.1% | 229 | 100% | yes |

"Every query word in the top name" was tried first and rejected before the table: the fixtures and the 24 cases put the group words in the
context, so the name holds the verb only. It would drop recall to 0.

V2 is the variant with the fewest errors that meets the limit. V1 has fewer errors but loses 4 of the 18 correct winners in the 24-case set:
each has one word in the query (ticket, map, meter, appointment) that the page does not have, and the winner leads by 0.75.
The value 0.75 for the margin is read off those 4 cases: it is the smallest lead that keeps them. It is a fit to a small set.

## Result (shipped rule)

| split | cases | present | top-1 right | correct `supported` | rule errors | `ambiguous` | `insufficient_evidence` | recall |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| all | 1000 | 600 | 600 | 439 | 133 | 348 | 80 | 73% |
| dev | 750 | 450 | 450 | 329 | 100 | 261 | 60 | 73% |
| held out | 250 | 150 | 150 | 110 | 33 | 87 | 20 | 73% |

Per kind, all 1,000 cases:

| kind | cases | present | top-1 right | correct `supported` | rule errors | `ambiguous` | `insufficient_evidence` | recall |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| absent_none | 40 | 0 | 0 | 0 | 0 | 0 | 40 | n/a |
| absent_partial | 80 | 0 | 0 | 0 | 14 | 66 | 0 | n/a |
| absent_superset | 40 | 0 | 0 | 0 | 40 | 0 | 0 | n/a |
| absent_tie | 40 | 0 | 0 | 0 | 0 | 40 | 0 | n/a |
| absent_wrong_verb | 40 | 0 | 0 | 0 | 0 | 40 | 0 | n/a |
| clear | 240 | 240 | 240 | 240 | 0 | 0 | 0 | 100% |
| close | 160 | 160 | 160 | 0 | 0 | 160 | 0 | 0% |
| many_absent | 80 | 0 | 0 | 0 | 79 | 1 | 0 | n/a |
| many_present | 120 | 120 | 120 | 119 | 0 | 1 | 0 | 99% |
| single_absent_none | 40 | 0 | 0 | 0 | 0 | 0 | 40 | n/a |
| single_absent_verb | 40 | 0 | 0 | 0 | 0 | 40 | 0 | n/a |
| single_present | 80 | 80 | 80 | 80 | 0 | 0 | 0 | 100% |


Regression set (24 cases): 18 top-1 right, 18 correct `supported`, 0 errors, 6 `ambiguous`, recall 100%.

| set | rule errors before | after | correct `supported` before | after | `ambiguous` before | after | `insufficient_evidence` |
|---|---:|---:|---:|---:|---:|---:|---:|
| dev (750) | 209 | 100 | 329 | 329 | 152 | 261 | 60 |
| held out (250), scored once | 70 | 33 | 110 | 110 | 50 | 87 | 20 |

Held-out errors went from 70 to 33 (47% fewer). Dev went from 209 to 100 (52% fewer). The held-out result is in line with dev.

## What is left

- 33 held-out errors (100 dev, 133 in all 1,000 cases) remain. They are `absent_superset` (one strong row with a qualifier: "Red Atlas Annex" for "Red Atlas"),
  `many_absent` (79 of 80, same cause) and 14 `absent_partial` with a lead of 1.5 or more. All have coverage 1 or a large margin. The
  8 features cannot tell a qualifier row from a true match. Step B tries features for that.
- All 160 close cases stay `ambiguous`. Recall of correct winners stays 73 percent.

## Not tested

- Windows, real pages, other languages, a release build.
- The margin 0.75 and coverage 0.75 values come from 4 cases of the 24-case set. Real cases may need other values.
