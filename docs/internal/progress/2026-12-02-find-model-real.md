# Find-confidence model retrained on real pages

Date: 2026-12-02. Build: `bare-mcp` from this branch (Linux x86-64 release; Windows x86-64 MSVC, cross-built with `cargo xwin`).
Earlier steps: `2026-12-02-find-real-cases.md` (corpus, build 3), `2026-12-02-find-confidence-model.md` (fixture model), `2026-12-02-find-rule-tight.md` (rule).

## Result in short

- The model is still in shadow. It never sets `match_status`.
- Dev cross-validation reaches the target: recall 67.2% against 50.8% for the rule (+16.4 points), with 45 incorrect `supported` against 46.
- Held-out sites fail the new gate on both OSes. Incorrect `supported` is 24 against 26 (pass). Recall is 64.9% against 55.2% (+9.7 points; the gate needs +15).
- Linux and Windows give the same answer on all 1,328 held-out cases: status, top-1 right and model verdict. No case differs.
- Held-out sites were scored once on Linux and once on Windows. The weights were frozen before both runs. No second Linux run was made.
- The model may not go on by default. The next step is a decision for Arjun (see "Open").

## Gate (Arjun, 2026-12-02, replaces the one in `FINAL-model.md`)

On held-out sites, per OS: model incorrect `supported` is at most the rule's, and model recall of correct winners is at least the rule's plus 15 points.
Recall is correct `supported` over cases where the first match is the target. `tools/bench/ranking/real_score.py` applies it.

## Data

| item                                             |                                                                               value |
| ------------------------------------------------ | ----------------------------------------------------------------------------------: |
| dev sites / cases scored                         |                                     187 / 2,650 (2,672 in the list; 22 unreachable) |
| dev unique winners (the cases the model decides) |                                                        1,435 (766 right, 669 wrong) |
| dev top-1 right (recall denominator)             | 941 (175 of them are ties or `insufficient_evidence`, so the model cannot win them) |
| held-out sites / cases scored                    |                                      86 / 1,313 (1,328 in the list; 15 unreachable) |

The split is `real-split.json`, frozen before any page was fetched. `fit` reads only `split: dev` rows. A test flips the held-out rows and checks that the model does not change.
Highest recall the model can reach on dev: 766 / 941 = 81.4%.

## Model

Logistic regression on the nine features, each cut into bins. Each bin has one weight (the earlier model had one weight per feature, so a feature had to be a straight line in its bin number).
Weights are whole numbers in units of 1/16. The threshold is folded into the bias: a unique winner is `supported` when bias plus the weights of its nine bins is 0 or more.
Integer sums are exact, so Rust and Python give the same score. No sign constraint: the data gives `exact_name` a positive weight, and `margin` a non-decreasing one.
Size: 58 `i8` weights + 1 `i16` bias = 60 bytes. Schema is 2 (the bin layout changed); ranker version stays 1.

| feature         | edges                                        | weight of each bin, in 1/16                |
| --------------- | -------------------------------------------- | ------------------------------------------ |
| role_overlap    | 1e-9, .2, .3, .4, .5, .6, .7, .8, .9, 1-1e-9 | -14, 13, 1, -2, 0, 1, 0, 0, 0, 0, 0        |
| name_overlap    | same                                         | -18, -9, -16, -15, -1, 0, 14, 9, 18, 1, 17 |
| context_overlap | same                                         | 0, -1, -3, -1, 0, 1, -1, 0, 9, 2, -5       |
| margin          | .5, 1, 2                                     | -7, -3, 2, 7                               |
| tied_best       | none (always 1 for a unique winner)          | 0                                          |
| candidates      | none (see below)                             | 0                                          |
| coverage        | .3, .5, .6, .75, .9, 1-1e-9                  | -8, -12, -22, 3, 13, 3, 24                 |
| exact_name      | 1                                            | -11, 11                                    |
| extra_words     | 1, 2, 3, 4, 6, 9, 14, 22, 40                 | 24, -2, 7, 8, 2, 1, 3, -7, -4, -31         |

Bias with threshold: 2 (threshold 8 on the out-of-fold scores; fitted bias 10). `l2` 0.003, 1,500 Adam steps, zero start (no randomness). Full weights: `tools/bench/ranking/find-confidence-weights.json`.

The three known problems, and what was done:

- `candidates`: dropped (one bin). Every candidate of a page has the same value, and on real pages 88% sit in the top bin.
- `exact_name`: the sign constraint is gone. It now has weight +11 in the bin 1 and -11 in the bin 0 (1 wrong winner against 196 right ones when the name is exact).
- `extra_words`: bin edges now run to 40 words (they stopped at 8). The weights are L2-regularised and go from +24 (0 extra words) to -31 (40 or more), so a card around a link no longer cancels everything.

## How the choices were made (dev only)

Cross-validation by site inside dev: 5 folds from `sha256("cv1" + site) % 5`. Weights, edges, `l2` and the threshold come from the out-of-fold scores.
The threshold is the highest integer cut that keeps incorrect `supported` at or below the rule's on dev (46) and has the most correct `supported`.
Correct `supported` at 46 incorrect or fewer, out of fold (941 right winners; the rule has 478 = 50.8%; the target is 620 = 65.9%):

| model                                                                   | weights | correct `supported` |         recall |
| ----------------------------------------------------------------------- | ---: | ------------------: | -------------: |
| old design (one weight per feature, old edges, retrained)               |    9 |                 569 |          60.5% |
| same, `candidates` dropped                                              |    9 |                 584 |          62.1% |
| same, edges tuned by coordinate descent                                 |    9 |                 591 |          62.8% |
| one weight per bin, coarse edges (28 bins)                              |   28 |                 605 |          64.3% |
| one weight per bin, tuned edges (38 bins)                               |   38 |                 598 |          63.5% |
| one weight per bin, fine overlap edges (41 bins)                        |   41 |                 615 |          65.4% |
| one weight per bin, finer edges (**this model**, 58 bins), 3 fold seeds |   58 |          624 to 631 | 66.3% to 67.1% |

A model with one weight per feature does not reach +15 on dev, whatever the edges. One weight per bin does, and this model is the only one tested on 3 fold seeds, and it reached the line on all 3.
The edges are chosen on the same cross-validation as the weights, and the threshold is the best cut on the out-of-fold scores, so the dev number is optimistic. The held-out gap below (about 7 points) is of that size.

## Dev cross-validation (rule against model)

| variant             | cases | top-1 right | incorrect `supported` | correct `supported` | recall | `ambiguous` | `insufficient_evidence` |
| ------------------- | ----: | ----------: | --------------------: | ------------------: | -----: | ----------: | ----------------------: |
| rule                |  2650 |         941 |                    46 |                 478 |  50.8% |        1652 |                     474 |
| model (out of fold) |  2650 |         941 |                    45 |                 632 |  67.2% |        1499 |                     474 |

Trade-off, out of fold (incorrect `supported` -> correct `supported`): 3 -> 268, 10 -> 393, 20 -> 492, 25 -> 541, 30 -> 575, 35 -> 593, 40 -> 619, 45 -> 632, 55 -> 642, 70 -> 658.
The +15 line (620) needs between 40 and 45 incorrect. There is no room: at 36 incorrect the model has 600 to 611 (64.0% to 65.0%, 3 fold seeds).

The final model (fitted on all of dev), on the 2,640 dev cases that the new build ran: rule 478 correct, 46 incorrect (51.0%); model 627 correct, 37 incorrect (66.9%). This is in-sample.
10 of the 2,650 dev cases (one page) timed out in this run ("no reply in 10 s") and are not in these 2,640. The rule status of the other cases equals build 3 on every case.

Rust and Python parity: `python3 tools/train-find-confidence.py parity CASES RUN W.json` on all 2,640 dev cases: 0 differ (bins, score and verdict). Also 0 of 1,313 differ on the held-out Linux run and on the held-out Windows run.

## Held-out (86 sites, 1,313 scored cases)

Same weights on both OSes. The Windows run uses the same frozen pages, served from the Linux host to the VM at `10.0.2.2`, and a Windows `bare-mcp.exe` driven over ssh.

| OS      | variant | cases | top-1 right | correct `supported` | incorrect `supported` | `ambiguous` | `insufficient_evidence` | recall |
| ------- | ------- | ----: | ----------: | ------------------: | --------------------: | ----------: | ----------------------: | -----: |
| Linux   | rule    |  1313 |         484 |                 267 |                    26 |         802 |                     218 |  55.2% |
| Linux   | model   |  1313 |         484 |                 314 |                    24 |         757 |                     218 |  64.9% |
| Windows | rule    |  1313 |         484 |                 267 |                    26 |         802 |                     218 |  55.2% |
| Windows | model   |  1313 |         484 |                 314 |                    24 |         757 |                     218 |  64.9% |

Gate verdict:

| OS      | incorrect `supported` at most the rule's | recall at least rule + 15 points (70.2%) | verdict |
| ------- | ---------------------------------------- | ---------------------------------------- | ------- |
| Linux   | yes (24 against 26)                      | no (64.9%, +9.7)                         | FAIL    |
| Windows | yes (24 against 26)                      | no (64.9%, +9.7)                         | FAIL    |

The model wins 47 correct `supported` cases and loses 2 wrong ones. It needs 70.2% = 340 correct `supported`, 26 more.

Per case kind (both OSes):

| case kind   | variant      | cases | correct `supported` | incorrect `supported` | recall |
| ----------- | ------------ | ----: | ------------------: | --------------------: | -----: |
| present     | rule         |   763 |                 267 |                    18 |  55.2% |
| present     | model        |   763 |                 314 |                    17 |  64.9% |
| absent_near | rule         |   297 |                   0 |                     8 |    n/a |
| absent_near | model        |   297 |                   0 |                     7 |    n/a |
| absent_pool | rule / model |   253 |                   0 |                     0 |    n/a |

Per site kind, recall rule -> model: edu 44.4 -> 66.7, news 46.9 -> 65.6, reference 56.5 -> 73.9, docs 62.6 -> 71.4, gov 60.4 -> 69.8, dashboard 58.5 -> 68.3, nonprofit 51.4 -> 61.1, saas 42.6 -> 52.5,
search 55.6 -> 61.1, travel 52.2 -> 56.5, shop 16.7 -> 25.0, forum 77.5 -> 77.5. Recall is not lower on any kind. Incorrect `supported` rises by 1 on dashboard, nonprofit and reference and falls on saas, shop, travel. Shop has 12 right winners, so its numbers are noise.
Full tables: run `real_score.py` (see "Reproduce").

## Top 20 remaining model mistakes (dev sites, final model, in-sample)

37 incorrect `supported` and 12 correct winners that the rule has and the model does not. Bins: role, name, context, margin, tied, candidates, coverage, exact, extra words.
Most groups have one case, so the list is a sample of the tail, not a pattern. Two patterns do show: a name that is a part of a longer title ("Sir Michael Caine: ...", "Static Code Analysis")
and a query word that the page has in another control ("close find field" -> "Search field").

|   # | kind            | count | bins                          | example query                                  | example pick                                                                                                           |
| --: | --------------- | ----: | ----------------------------- | ---------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------- |
|   1 | lost_correct    |     3 | [0, 7, 7, 2, 0, 0, 4, 0, 8]   | open pandas pydata org                         | pandas.pydata.org                                                                                                      |
|   2 | lost_correct    |     3 | [0, 7, 0, 2, 0, 0, 4, 0, 1]   | open red hat enterprise                        | Red Hat Enterprise Linux                                                                                               |
|   3 | wrong_supported |     2 | [0, 6, 0, 1, 0, 0, 3, 0, 0]   | close find field                               | Search field                                                                                                           |
|   4 | wrong_supported |     2 | [0, 10, 0, 3, 0, 0, 6, 0, 8]  | lietuvių                                       | lietuvių (Lithuanian)                                                                                                  |
|   5 | lost_correct    |     2 | [0, 7, 5, 2, 0, 0, 4, 0, 8]   | select request permission for                  | request permission for a file already on the internet                                                                  |
|   6 | wrong_supported |     1 | [0, 5, 10, 3, 0, 0, 6, 0, 6]  | sir obituary                                   | Sir Michael Caine: one of the greatest British film stars                                                              |
|   7 | wrong_supported |     1 | [2, 6, 2, 1, 0, 0, 4, 0, 0]   | read more about ocean link                     | Read more about Next                                                                                                   |
|   8 | wrong_supported |     1 | [1, 3, 8, 1, 0, 0, 6, 0, 6]   | the little secrets getting your dream job link | The Dirty Little Secrets ...                                                                                           |
|   9 | wrong_supported |     1 | [0, 7, 7, 2, 0, 0, 4, 0, 4]   | duplicate and choosing apps                    | Finding and choosing apps                                                                                              |
|  10 | wrong_supported |     1 | [0, 7, 7, 3, 0, 0, 4, 0, 4]   | unsubscribe table of contents                  | Complete table of contents                                                                                             |
|  11 | wrong_supported |     1 | [2, 5, 5, 1, 0, 0, 6, 0, 4]   | the c tutorial link                            | C++ The language behind games & engines                                                                                |
|  12 | wrong_supported |     1 | [1, 5, 1, 1, 0, 0, 4, 0, 8]   | the verify support core extensions link        | Active Support Core Extensions                                                                                         |
|  13 | wrong_supported |     1 | [0, 10, 10, 3, 0, 0, 6, 0, 5] | surveys programs                               | Survey of Income and Program Participation (SIPP) Conducted annually                                                   |
|  14 | wrong_supported |     1 | [0, 7, 5, 1, 0, 0, 4, 0, 6]   | print macedonia permanent representatives      | North Macedonia - Permanent Representatives                                                                            |
|  15 | wrong_supported |     1 | [0, 10, 10, 3, 0, 0, 6, 1, 8] | build                                          | Build                                                                                                                  |
|  16 | wrong_supported |     1 | [3, 6, 6, 2, 0, 0, 6, 0, 7]   | feature flags link                             | Feature Flags                                                                                                          |
|  17 | wrong_supported |     1 | [0, 7, 0, 2, 0, 0, 4, 0, 6]   | use 2026 gartner magic                         | Named a Leader in 2026 Gartner® Magic Quadrant™ for Cloud and AI Financial Management Tools                            |
|  18 | wrong_supported |     1 | [0, 10, 10, 2, 0, 0, 6, 0, 5] | static code                                    | Static Code Analysis                                                                                                   |
|  19 | wrong_supported |     1 | [0, 10, 0, 3, 0, 0, 6, 0, 6]  | 2026 gartner magic quadrant                    | Named a Leader in 2026 Gartner® Magic Quadrant™ for Cloud and AI Financial Management Tools                            |
|  20 | wrong_supported |     1 | [0, 10, 10, 3, 0, 0, 6, 0, 7] | korea mexico                                   | Australia Brazil Canada (EN) France Germany India Japan Korea Mexico Netherlands Singapore Spain Sweden United Kingdom |

Rows 15 and 16 are wrong by the oracle, but the pick has the exact name ("build" -> "Build"; "feature flags" -> "Feature Flags"). to verify: another control on the page is the target. These may be doubtful cases of the corpus, not model faults.

## What changed in the code

- `tools/train-find-confidence.py`: trains on the real cases (dev only), per-bin integer weights, cross-validation by site, threshold from out-of-fold scores, `fit` and `parity`.
  The `eval` command is gone; `real_score.py` scores a run. The fixture-based fit is gone (the fixtures stay for the rule).
- `crates/drive/src/ranktext.rs`: new `BIN_EDGES`, `BIN_OFFSETS`, `BIN_COUNT`. `findmodel.rs`: schema 2, `i8` weights, integer score. `findmodel_weights.rs`: the new weights. `snap.rs`: tests use the new bins.
- `tools/bench/ranking/real_score.py`: the new gate (the 100-error and 40-per-OS floor is gone). `real_run.py`: `--page-host` to run a build in the VM.
- The rule (`ranktext::status`) is not changed. `BARE_FIND_MODEL=off` still turns the shadow verdict off.

## Not tested

- The model is not on by default. `match_status` is unchanged, so no agent sees a different answer.
- Latency and memory of the new scoring path: not measured. It is 9 table reads and 9 integer adds, with no heap (`findmodel_alloc` test passes). The earlier budget (p95 +1 ms, +1 MiB) was not re-checked.
- Only one held-out run per OS. A second Linux run was not made, because no change was chosen on dev that could close a 5-point gap.
- Windows pages came from the Linux host; Windows-only page behaviour (fonts, locale) is not in the corpus.
- The corpus is frozen HTML without JavaScript, with queries made by rules. Agent-written queries, other languages and logged-in pages are not covered.
- The weights do not use held-out data, but the gap between dev CV (+16.4) and held out (+9.7) shows that dev selection is optimistic. A new corpus would give a fair test.
- The Windows VM (`winvm`) was already running when this task started (another session). It is left running.
- 10 dev cases (one page) timed out once. They are out of the dev score of the final model only, not out of the training set (the training used the build-3 run of all 2,650).

## Open

The gate fails by 5.5 points of recall on both OSes. Options for Arjun: (1) accept +9.7 points at fewer wrong `supported` as enough and turn the model on (changes the gate), (2) keep it in shadow
and collect beta labels, or (3) add a feature that tells "the name is a part of a longer title" apart (the 20 mistakes above), then retrain and use the second held-out run.

## Reproduce

```sh
cargo build --release --locked -p bare-mcp
python3 tools/bench/ranking/real_run.py target/release/bare-mcp /data/bare-tmp/find-real/pages tools/bench/ranking/real-cases.jsonl /tmp/dev.jsonl --split dev --jobs 12
python3 tools/train-find-confidence.py fit tools/bench/ranking/real-cases.jsonl /tmp/dev.jsonl --out tools/bench/ranking/find-confidence-weights.json --rust-out crates/drive/src/findmodel_weights.rs
python3 tools/train-find-confidence.py parity tools/bench/ranking/real-cases.jsonl /tmp/dev.jsonl tools/bench/ranking/find-confidence-weights.json
python3 tools/bench/ranking/real_run.py target/release/bare-mcp /data/bare-tmp/find-real/pages tools/bench/ranking/real-cases.jsonl /tmp/held.jsonl --split held_out --jobs 8
python3 tools/bench/ranking/real_score.py tools/bench/ranking/real-cases.jsonl /tmp/held.jsonl --label Linux
```

`fit` takes a few minutes. Run it on the dev run of the same build whose `BIN_EDGES` match `EDGES` in the trainer (`parity` checks that). Held-out runs: once per OS and per frozen model.
