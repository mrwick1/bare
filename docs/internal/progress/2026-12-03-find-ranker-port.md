# Find ranker port (opt-in `BARE_FIND_RANKER=model`)

Branch `feat/find-ranker-port`. The learned ranker of the lab runs in Rust. It is off unless `BARE_FIND_RANKER=model`.

## What changed

- `crates/drive/src/findrank.rs`: BERT normalizer, WordPiece, the potion table (f16), the projection, the 65 features and the logistic regression.
- `crates/drive/data/findrank/`: `table.f16` (15,118,336 bytes), `vocab.txt`, `projection.f32`, `linear.json`. Made by `tools/bench/ranking/export_ranker.py`.
- `crates/drive/src/snap.rs` (`find`, `Cand`): with the variable set, the score of each candidate is the model probability. `BARE_FIND_DUMP` keeps the weighted score in `score` and adds `model`.
- `crates/drive/Cargo.toml`: dependency `bare-unicode` (NFD and general category tables). `Cargo.lock` gets one line.
- Fix found by the replay: the tie-break sort of `find` treated scores within 1e-9 as equal. That is not a total order for probabilities, and `sort_by` panicked on 88 of 296 cases. With the model, only equal scores tie now. The rule path is unchanged.

## Tests

- `findrank_tokenizer_tests.rs`: ids equal Python `tokenizers` for 11 strings.
- `findrank_parity_tests.rs`: every feature and probability of 5 recorded finds (about 1,200 candidates) within 1e-4 of Python. At 1e-9 it fails (f16 table error is about 6e-5 on a similarity), so the test compares real values.
- `crates/mcp/tests/find_ranker_model_tests.rs`: "log into my account" picks "Sign in" with the variable set. No `model` key in the dump without it or with another value.

## Replay (296 public cases, 8 jobs, release build)

`real_run.py` passes only a fixed environment to the binary, so `BARE_FIND_RANKER` did not reach it. The replay ran through a wrapper script that sets the variable (kept outside the repo).

- Agreement of the top `model` pick with `scored-proj-0.001-5.json`: **296 of 296**. 0 errors.

## Cost (this machine, one run set of 3)

Largest page: `github-docs` (2.7 MB, 145 candidates), query "create an account", one session, 6 finds.

| Build / switch | first find | median of the next 5 |
| --- | --- | --- |
| base `e962060a`, unset | 6.0 / 14.1 / 7.7 ms | 2.0 / 2.7 / 2.8 ms |
| new, unset | 6.1 / 10.3 / 6.0 ms | 2.0 / 2.7 / 2.0 ms (3 runs: 2.0, 2.7, 1.9 to 2.7) |
| new, `model` | 33.9 / 41.5 / 42.3 ms | 19.9 / 31.4 / 29.3 ms |

The model path is about 10x the rule path on this page (+18 to +27 ms per find). This is over the 3x limit of the brief. Hypothesis: each candidate embeds up to three texts (name, name with context, href), so one find encodes about 3 x 145 texts. Not profiled.

Release binary of `bare-mcp`: 23,593,976 bytes before, 39,252,376 bytes after (+15,658,400 bytes, the table).

## Not tested

- Windows build. The code has no platform code.
- Peak memory with the model.
- `match_status` with the model: it still uses the margin rule of `ranktext::EPSILON` (0.5) on the scores, which are now probabilities in 0 to 1. Status is almost always `ambiguous`. Out of scope here.
- A unit test for the sort panic. The replay covers it (88 cases failed before the fix, 0 after).
