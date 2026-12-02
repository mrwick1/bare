# Find rule errors on the hard fixtures

Date: 2026-12-02. Platform: Linux x86-64 only. Windows is not run.

The rule is `match_status` of ranked find (`crates/drive/src/ranktext.rs`, `status()`). This report counts its errors on 1,000 generated
cases in 40 families, and on the 24 older cases. This work adds the 8-feature vector (`snap::Features::binned`, bin edges in
`ranktext::BIN_EDGES`). The vector does not change `match_status` and does not show in any reply.

## Terms

- Present case: the page has the target. The oracle is the index of the target. Absent case: it has none.
- Top-1 right: the first match of find is the target.
- Correct `supported`: status `supported` and top-1 right.
- Rule error: status `supported` and the first match is not the target, or the target is absent.
- Recall: correct `supported` over top-1 right.

## How the cases are made

`tools/bench/ranking/hard_cases.py` makes the cases. Each case has a task phrase "Verb Adjective Noun" and a page of buttons in groups.
The target is the button whose group is exactly the entity of the phrase and whose name is the verb. A group with a qualifier, another
noun or another verb is not the target. The builder writes the oracle, not the ranker. Each family has its own verbs, a 2-word or 3-word
entity name, and its own share of filler rows that have the verb. The 25 cases of a family have a fixed mix of kinds:

| kind | per family | what it is |
|---|---:|---|
| clear | 6 | present, 3 to 9 rows, one full match |
| close | 4 | present, long phrase, a rival lacks one word: margin 0.23 to 0.25 |
| single_present | 2 | one row, the target |
| single_absent_verb | 1 | one row, other entity, same verb |
| single_absent_none | 1 | one row, the entity of the phrase with another verb |
| absent_superset | 1 | one strong row: the entity plus a qualifier ("Red Atlas Annex") |
| absent_partial | 2 | one strong row that is one word or more short of the entity |
| absent_wrong_verb | 1 | the entity has another verb; a near entity has the verb |
| absent_none | 1 | no row shares the verb or the entity |
| absent_tie | 1 | 2 or 3 near rows tie |
| many_present | 3 | present, 10 to 40 rows, near-miss siblings |
| many_absent | 2 | absent, 10 to 40 rows, near-miss siblings and one qualifier row |

Split (`tools/bench/ranking/hard-split.json`): 30 families for development, 10 held out. The list was fixed before any run: every fourth
family, from the fourth. The 24 older cases (`held-out.jsonl`) are a regression set and are not in the 1,000.

## Result

Build: `bare-mcp` debug build of this branch, seed 1, 25 cases per family.

| split | cases | present | top-1 right | correct `supported` | rule errors | `ambiguous` | `insufficient_evidence` | recall |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| all | 1000 | 600 | 600 | 439 | 279 | 202 | 80 | 73% |
| dev | 750 | 450 | 450 | 329 | 209 | 152 | 60 | 73% |
| held out | 250 | 150 | 150 | 110 | 70 | 50 | 20 | 73% |

| dev family | cases | present | top-1 right | correct `supported` | rule errors | `ambiguous` | `insufficient_evidence` | recall |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| pharmacy | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| airline | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| hotel | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| gym | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| bank | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| postal | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| hospital | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| garage | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| rental | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| theatre | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| zoo | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| farm | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| studio | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| newsroom | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| court | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| harbor | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| depot | 25 | 15 | 15 | 11 | 6 | 6 | 2 | 73% |
| lab | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| workshop | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| bakery | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| florist | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| daycare | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| camping | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| gallery | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| telecom | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| utility | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| taxi | 25 | 15 | 15 | 10 | 7 | 6 | 2 | 67% |
| conference | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| tournament | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| surgery | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |

| held-out family | cases | present | top-1 right | correct `supported` | rule errors | `ambiguous` | `insufficient_evidence` | recall |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| cinema | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| school | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| festival | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| kitchen | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| council | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| observatory | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| petshop | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| archive | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| parking | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |
| election | 25 | 15 | 15 | 11 | 7 | 5 | 2 | 73% |

| kind | cases | present | top-1 right | correct `supported` | rule errors | `ambiguous` | `insufficient_evidence` | recall |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| absent_none | 40 | 0 | 0 | 0 | 0 | 0 | 40 | n/a |
| absent_partial | 80 | 0 | 0 | 0 | 80 | 0 | 0 | n/a |
| absent_superset | 40 | 0 | 0 | 0 | 40 | 0 | 0 | n/a |
| absent_tie | 40 | 0 | 0 | 0 | 0 | 40 | 0 | n/a |
| absent_wrong_verb | 40 | 0 | 0 | 0 | 40 | 0 | 0 | n/a |
| clear | 240 | 240 | 240 | 240 | 0 | 0 | 0 | 100% |
| close | 160 | 160 | 160 | 0 | 0 | 160 | 0 | 0% |
| many_absent | 80 | 0 | 0 | 0 | 79 | 1 | 0 | n/a |
| many_present | 120 | 120 | 120 | 119 | 0 | 1 | 0 | 99% |
| single_absent_none | 40 | 0 | 0 | 0 | 0 | 0 | 40 | n/a |
| single_absent_verb | 40 | 0 | 0 | 0 | 40 | 0 | 0 | n/a |
| single_present | 80 | 80 | 80 | 80 | 0 | 0 | 0 | 100% |


Regression set (24 cases, before this work: 18 top-1 right, 18 present `supported`, 0 absent `supported`):

| all | cases | present | top-1 right | correct `supported` | rule errors | `ambiguous` | `insufficient_evidence` | recall |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| all | 24 | 18 | 18 | 18 | 0 | 6 | 0 | 100% |

## What the numbers say

- The rule makes 279 errors in 1,000 cases (70 of 250 in the held-out families). All are absent cases with a `supported` status. The rule
  never ranks a wrong row first on a present case. So the stop rule (wrong `supported` below about 1 to 2 percent) does not apply to these fixtures.
- These fixtures are built to contain strong distractors. The error rate is a property of the mix, not an estimate for real pages.
- The families differ in vocabulary, name length and filler. They do not differ in the mix of kinds, so the per-family rates are almost equal.
  A gate that holds out whole families gets 10 nearly equal folds. The real held-out data must supply the variety.
- 93 of the 279 errors (absent_superset 25 of 40, many_absent 68 of 79) have the same raw feature vector as a correct `supported` case.
  The 8 features cannot separate them. At most 186 of 279 errors (67 percent) can go away with these features.
- All 160 close cases get `ambiguous`. The rule gives up the correct winner there. Recall is 73 percent, and the model can recover it with the margin bins.
- The margin of all close cases is between 0.2308 and 0.25, from the debug features.

## Reproduce

```sh
cargo build --locked -p bare-mcp
python3 tools/bench/ranking/hard_cases.py /tmp/hard.jsonl --seed 1 --per-family 25
python3 tools/bench/ranking/find_cases.py target/debug/bare-mcp /tmp/hard.jsonl --features-out /tmp/hard-features.jsonl --cases-out /tmp/hard-cases.jsonl
python3 tools/bench/ranking/find_rule_report.py /tmp/hard.jsonl /tmp/hard-cases.jsonl --split tools/bench/ranking/hard-split.json
# regression set
python3 tools/bench/ranking/find_cases.py target/debug/bare-mcp tools/bench/ranking/held-out.jsonl --cases-out /tmp/old-cases.jsonl
python3 tools/bench/ranking/find_rule_report.py tools/bench/ranking/held-out.jsonl /tmp/old-cases.jsonl
```

The generator gives identical files for one seed (tested in `hard_cases_test.py`).

## Not tested

- Windows. The pages and the script do not depend on the OS, but no Windows run exists. The lab gate needs 40 errors per OS.
- Real pages, other languages, and controls that are not buttons in groups.
- The 8-feature vector has unit tests only. No model uses it yet.
- The release build. The counts come from the debug build; the rule has no timing in it.
