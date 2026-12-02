# Ranked find: dump every candidate for the ranker lab

Date: 2026-12-02. Earlier steps: `2026-12-02-find-real-cases.md` (corpus), `2026-12-02-find-model-real.md` (confidence model).

## Why

The direction changed (Arjun, 2026-12-02). The model will rank the candidates of a ranked find, not only grade the top pick. Training a ranker needs every
candidate of each case. The harness kept only the top pick.

Dev-split numbers that led to this change (no held-out data used):

- Dev top-1 is right in 941 of 1,545 present cases (61%). A confidence model cannot win a case where top-1 is wrong.
- In 316 of 536 wrong dev cases, a query with the exact name of the target still leaves the target out of the top 5.
- The weights are role 1, name 2, context 3 (`crates/mcp/src/ranking.rs`). Nearby text can outweigh an exact name.
- `ranktext::words` keeps filler words ("the", "with", "us", "look", "for", "link"). They match news headlines.

## What changed

- `BARE_FIND_DUMP=<file>`: each ranked find appends one JSON line with the query and every candidate in document order: `data-fr` mark, role, full name,
  context, enclosing place, flags, the 3 features, the score and the visible box. Unset, the find does no extra work.
- `tools/bench/ranking/real_run.py --dump` (local builds only) stores the list as `all` in each output row.
- `real_cases_test.py::test_gate_arithmetic` follows the gate of #1264. It failed on main before this change.

## Checks

- `crates/mcp/tests/find_candidate_dump_tests.rs`: one find on an 8-candidate page gives one line with all 8, in document order, with features, score and box.
- `find_match_status_tests.rs`: 10 passed. `real_cases_test.py`: 7 passed.
- Smoke run on 25 frozen BBC cases: status and top-1 match the build-3 run on all 25. About 210 candidates per case.

## Not tested

- Windows. The dump writes a local file; `--dump` does not work over the ssh runner.
- Cost: the dump runs only with the variable set, so no cost row runs.
