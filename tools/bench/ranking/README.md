# Held-out control selection

Freeze these gates before evaluating fixtures. A live fallback needs at least
a 10 percentage point top-1 gain over default ranked find, zero picks on
absent-target cases, p95 of at most twice the one-session baseline find RTT
with an absolute ceiling of 250 ms, and peak RSS overhead of at most 25% of
the one-session MCP baseline. Apply all gates. The latency allowance limits
the cost of one extra attempt. The RSS allowance limits the impact on session
density. Measure local model startup in the offline run. A small synthetic
corpus is a screening gate. It cannot establish live accuracy.

Each labeled fixture describes a synthetic site and lists the controls in DOM
order. Feature columns match drive's query word overlap with the role, name,
and nearest semantic context. Indexes use zero-based DOM order. A null label
means the requested control is absent. The offline model sees the same
ordered candidate text for every case, without the answer or features.
Training feedback comes from synthetic sites outside the held-out set.

```sh
python3 tools/train-element-ranker.py tools/bench/ranking/feedback.jsonl \
  tools/bench/ranking/held-out.jsonl /path/to/new-weights.json \
  --llm-command "python3 tools/bench/ranking/llama_pick.py /path/to/qwen3-4b.gguf"
```

The adapter runs on CPU against a local GGUF. It uses four threads,
temperature zero, and one model launch per fixture. It sends no network
requests. Classify invalid output and timeouts as model errors. An error
does not count as a correct abstention.

## Hard find fixtures (rule errors)

`hard_cases.py` writes 40 seeded families of find cases, 25 per family by default. Each case declares its oracle (a target index, or
`null` for absent) when the generator builds it. `hard-split.json` freezes 30 families for development and 10 held out. `held-out.jsonl`
above stays as the 24-case regression set. `find_cases.py --cases-out` writes the status and pick of each case, and
`find_rule_report.py` counts the rule errors. Commands: `docs/internal/progress/2026-12-02-find-rule-errors.md`.

## Find confidence model

`tools/train-find-confidence.py` trains the model of `crates/drive/src/findmodel.rs` on the real-page cases below (dev sites only, one weight per bin), and checks it:
`fit` and `parity`. `find_latency.py` times a find with the model in shadow mode against `BARE_FIND_MODEL=off`. Result and commands:
`docs/internal/progress/2026-12-02-find-model-real.md`. The first version, trained on the fixtures, is in `2026-12-02-find-confidence-model.md`.

## Real-page find cases

`real_freeze.py`, `real_cases.py`, `real_run.py` and `real_score.py` measure the find rule and the shadow model on frozen public pages (273 sites, 4,000 cases, sites split
70/30 by `real-split.json`). The frozen pages stay out of git (`/data/bare-tmp/find-real/pages`); `real-corpus.jsonl` and `real-cases.jsonl` pin them by SHA-256. Result and
commands: `docs/internal/progress/2026-12-02-find-real-cases.md`.

## Ranker lab (real pages)

`ranker_lab.py` learns which candidate of a ranked find is the target, from a `real_run.py --dump` run and a model2vec table. It labels each
present case clean, ambiguous or hidden, and scores top-1 on clean cases. See `docs/internal/progress/2026-12-02-ranker-lab.md`.
