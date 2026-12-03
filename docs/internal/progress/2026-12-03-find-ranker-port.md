# Find ranker port (opt-in `BARE_FIND_RANKER=model`)

Branch `feat/find-ranker-port`. The learned ranker of the lab runs in Rust. It is off unless `BARE_FIND_RANKER=model`.

## What changed

- `crates/drive/src/findrank.rs`: BERT normalizer, WordPiece, the potion table (f16), the projection, the 65 features and the logistic regression.
- `crates/drive/data/findrank/`: `table.f16` (15,118,336 bytes, rows already projected), `vocab.txt`, `linear.json`. Made by `tools/bench/ranking/export_ranker.py`.
- `crates/drive/src/snap.rs` (`find`, `Cand`): with the variable set, the score of each candidate is the model probability. `BARE_FIND_DUMP` keeps the weighted score in `score` and adds `model`.
- `crates/drive/Cargo.toml`: dependency `bare-unicode` (NFD and general category tables). `Cargo.lock` gets one line.
- Fix found by the replay: the tie-break sort of `find` treated scores within 1e-9 as equal. That is not a total order for probabilities, and `sort_by` panicked on 88 of 296 cases. With the model, only equal scores tie now. The rule path is unchanged.

## Tests

- `findrank_tokenizer_tests.rs`: ids equal Python `tokenizers` for 11 strings.
- `findrank_parity_tests.rs`: every feature and probability of 5 recorded finds (about 1,200 candidates) within 1e-4 of Python. At 1e-9 it fails (f16 table error is about 6e-5 on a similarity), so the test compares real values.
- `crates/mcp/tests/find_ranker_model_tests.rs`: "log into my account" picks "Sign in" with the variable set. No `model` key in the dump without it or with another value.

## Replay (296 public cases, 8 jobs, release build)

`real_run.py` passes only a fixed environment to the binary, so `BARE_FIND_RANKER` did not reach it. The replay ran through a wrapper script that sets the variable (kept outside the repo).

- Agreement of the top `model` pick with `scored-proj-0.001-5.json`: **296 of 296**, 0 errors, also after the speed fixes.

## Cost (this machine, 3 runs each)

First version (projection at run time): `github-docs` (2.7 MB, 145 candidates), query "create an account", one session, 6 finds. The model path took 19.9 / 31.4 / 29.3 ms per find against 2.0 / 2.7 / 2.8 ms for the rule, about 10x. That was over the 3x limit.

Fix 1: the projection is linear, so the export bakes it into `table.f16` (`E @ W.T`) and Rust takes the mean of projected rows, then makes it length 1. This removed a 256x256 product for each of about 435 texts per find. Fix 2: each distinct text of a find is encoded once. Fix 3 (profile) was not needed.

| Page (candidates) | Build / switch | median of 5 finds | first find |
| --- | --- | --- | --- |
| `github-docs` (145) | base `e962060a`, unset | 2.0 / 2.7 / 2.8 ms | 6.0 / 14.1 / 7.7 ms |
| `github-docs` | fix 1, unset | 1.7 / 1.7 / 1.6 ms | 5.2 / 5.2 / 5.1 ms |
| `github-docs` | fix 1, `model` | 4.6 / 4.6 / 4.6 ms | 17.5 / 10.7 / 10.7 ms |
| `github-docs` | fix 1 and 2, unset | 1.6 / 1.6 / 1.7 ms | 5.1 / 5.2 / 5.2 ms |
| `github-docs` | fix 1 and 2, `model` | 4.8 / 4.6 / 4.4 ms | 17.4 / 10.6 / 10.5 ms |
| `rust-docs` (3198, largest of `find-real`), query "examples" | fix 1 and 2, unset | 6450 / 6476 / 6367 ms | 6226 / 6506 / 6306 ms |
| `rust-docs` | fix 1 and 2, `model` | 6677 / 6737 / 6685 ms | 6614 / 6612 / 6467 ms |

The model adds about 3 ms on `github-docs` (target: 5 ms) and about 250 to 300 ms on `rust-docs` (about 4%). The cache (fix 2) changed no median beyond the noise: the cost was the projection. Hypothesis: the first find is slower by 6 ms because the vocabulary map is built on first use.

The rule path itself takes about 6.4 s per find on `rust-docs`. That cost exists on `e962060a` too (not measured there) and is not part of this change.

Release binary of `bare-mcp`: 23,593,976 bytes before, 39,103,016 bytes after (+15,509,040 bytes, the table).

## Not tested

- Windows build. The code has no platform code.
- Peak memory with the model.
- The max feature difference to Python after the bake: the parity test passes at 1e-4, I did not measure the max.
- `match_status` with the model: it still uses the margin rule of `ranktext::EPSILON` (0.5) on the scores, which are now probabilities in 0 to 1. Status is almost always `ambiguous`. Out of scope here.
- A unit test for the sort panic. The replay covers it (88 cases failed before the fix, 0 after).
- The `rust-docs` rule-path time on the base build.

## Weights v2

The data files now hold model v2. It trains on the real-cases corpus and 3,929 intent-style queries on 312 corpus pages, written by
three model families (two rounds). v1 had 1,440 such queries.

Public set (296 queries, 37 live sites, judged scoring):

| Ranker | All | Intent | Paraphrase | Literal |
| --- | --- | --- | --- | --- |
| Current rule | 47.0% | 28.3% | 51.3% | 74.4% |
| v1 | 84.8% | 77.5% | 81.6% | 100% |
| v2 | 87.8% | 81.2% | 86.8% | 100% |

Site-split cross-validation of v2: round-1 intent queries 72.5% (v1 70.3%), corpus clean cases 96.4% (v1 97.3%). The public set has been
used to choose settings, so these numbers are optimistic. A fresh set of sites gives the final number.

Checks with v2: the parity test passes on the first 5 cases of the v2 export (1e-4), and the end-to-end test passes. The 296-case
replay ran with v1 only.
