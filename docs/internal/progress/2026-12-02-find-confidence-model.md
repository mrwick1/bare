# Find-confidence model, first weights (shadow mode)

Date: 2026-12-02. Platform: Linux x86-64 only. Windows is not run. Earlier steps: `2026-12-02-find-rule-tight.md` (rule),
`2026-12-02-find-feature-extra-words.md` (9 features).

The release gate uses real cases, not fixtures. These fixture numbers show direction only. The weights run in shadow mode: the model verdict
goes to the debug output of a find, and `match_status` stays the rule.

## What ships

- `tools/train-find-confidence.py` (Python stdlib only). `fit` trains L2 logistic regression on the 9 binned features for "the top match is
  right", on the unique winners of the development families only. A case with no name match, or a tie, stays with the rule. The seed is
  fixed (`--seed 1`). It refuses a split where a family is in both dev and held-out, and it drops every held-out row before any
  computation. Sign constraints are projected at every step: margin and exact name >= 0, tied-best count <= 0. The threshold is chosen on
  dev: among the thresholds that keep the recall of correct winners at 95% or more, the one with the fewest errors, then the most correct
  winners. `eval` and `parity` read the frozen weights.
- `crates/drive/src/findmodel.rs`: the model as a const (job `find-confidence`, schema 1, ranker 1; 9 f32 weights, bias, threshold). The
  trainer writes `findmodel_weights.rs`. Modes: shadow by default; `BARE_FIND_MODEL=off` selects the rule; a schema or ranker mismatch
  between the weights and the build selects the rule. There is no mode in which the model sets `match_status`.
- With `BARE_FIND_DEBUG` set, the structured reply of a ranked find has `features.bins` and `shadow` (`rule`, `model`, `score`). Without
  it nothing changes in any reply.
- Weights file: `tools/bench/ranking/find-confidence-weights.json`.

Weights (feature order: role, name, context overlap, margin, tied-best, candidates, coverage, exact name, extra words):

| role | name | context | margin | tied | candidates | coverage | exact | extra words | bias | threshold |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0.00064 | -0.278 | 0.488 | 0 | -0.00054 | -0.437 | 0.487 | 0 | -3.693 | -0.939 | 0.683 |

The margin and exact-name weights are 0: the constraint held them at 0 (the data wants a negative margin weight, because the many-row
absent cases lead by more than the close present cases). The exact-name bin is 0 in every fixture. The model is mostly `extra_words` and
`coverage`.

## Result, rule against model

Rule is the step A rule. The threshold and weights were frozen before the held-out run. Held-out was scored once.

| split | variant | cases | top-1 right | errors | correct `supported` | recall | `ambiguous` | `insufficient_evidence` |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| dev | rule | 750 | 450 | 100 | 329 | 73.1% | 261 | 60 |
| dev | model | 750 | 450 | 0 | 449 | 99.8% | 241 | 60 |
| held out | rule | 250 | 150 | 33 | 110 | 73.3% | 87 | 20 |
| held out | model | 250 | 150 | 0 | 150 | 100.0% | 80 | 20 |
| 24-case set | rule | 24 | 18 | 0 | 18 | 100.0% | 6 | 0 |
| 24-case set | model | 24 | 18 | 0 | 18 | 100.0% | 6 | 0 |

Close cases (present, a rival lacks one word): the rule gives `ambiguous` to all of them (120 in dev, 40 held out). The model gives it to
none: dev 120 to 0, held out 40 to 0. The one correct winner that the model still calls `ambiguous` in dev is a tie of `many_present`.

Held-out numbers are as good as dev; the STOP condition (errors more than double) did not apply.

These results are close to perfect because the fixtures make the answer easy for one feature: every wrong unique winner has a qualifier or a
missing word, and no correct winner has an extra word. They show that the pipeline works (training, bins, weights, Rust, parity). They do not
estimate accuracy on real pages. The lab gate on real cases decides whether the weights ever get authority.

## Costs

- Size: 9 f32 weights, 1 bias and 1 threshold are 44 bytes of numbers. The weights JSON is 1,020 bytes.
- Added p95 per find, release build, `tools/bench/ranking/find_latency.py`: shadow p95 0.288 ms, off p95 0.291 ms (n = 2,000 each, 40-row
  page, one find through the MCP pipe). The added p95 is -0.002 ms: below the noise of the pipe, far below the 1 ms target. The cost of
  `extra_words` (step B) is in both variants.
- Heap: `crates/drive/tests/findmodel_alloc.rs` counts allocations over 10,000 calls of `Features::binned` and `findmodel::verdict`: zero.
  The test shows the counter counts (a `Box` raises it).

## Parity

`python3 tools/train-find-confidence.py parity HARD FEATURES SPLIT WEIGHTS`: the verdict that the Rust build logs in `shadow.model` and the
verdict of the trainer (f32 products and sums in the same order) agree on all 1,000 cases and on the 24 cases. The largest score difference is
0.0. The check reads no label.

## Reproduce

```sh
cargo build --locked -p bare-mcp
python3 tools/bench/ranking/hard_cases.py /tmp/hard.jsonl --seed 1 --per-family 25
python3 tools/bench/ranking/find_cases.py target/debug/bare-mcp /tmp/hard.jsonl --features-out /tmp/hard-features.jsonl --cases-out /tmp/hard-cases.jsonl
python3 tools/train-find-confidence.py fit /tmp/hard.jsonl /tmp/hard-features.jsonl tools/bench/ranking/hard-split.json --out /tmp/w.json --rust-out /tmp/weights.rs
python3 tools/train-find-confidence.py eval /tmp/hard.jsonl /tmp/hard-features.jsonl tools/bench/ranking/hard-split.json /tmp/w.json --set dev
python3 tools/train-find-confidence.py parity /tmp/hard.jsonl /tmp/hard-features.jsonl tools/bench/ranking/hard-split.json /tmp/w.json
cargo build --release --locked -p bare-mcp && python3 tools/bench/ranking/find_latency.py target/release/bare-mcp
```

The features file must come from a build with the weights of the same ranker version. The bins do not depend on the weights.

## Not tested

- Windows, real pages, other languages. No real case was seen. The lab gate and the beta confirmation in `FINAL-model.md` are still ahead.
- The latency is end to end on Linux with a 40-row page. A page with thousands of candidates scores the same five candidates (the cut is
  before the score), but it was not timed.
- The fixtures cannot tell the model from `extra_words` alone. A real page where correct winners have extra words (price, rating) can
  break the 0 errors. Retrain on real cases before the gate.
- The seed changes the weights only a little on these fixtures (a test shows they differ); no stability run over many seeds.
