# Ranked find dump: reuse the boxes

Date: 2026-12-02. Follows `2026-12-02-find-candidate-dump.md` (#1265).

## Problem

`BARE_FIND_DUMP` asked for the visible box of each candidate a second time. On a large docs page (1,644 candidates) one ranked find took 4.52 s
without the dump and 9.28 s with it. 27 of 4,000 cases passed the 10 s harness timeout.

## Change

The visibility pass of ranked find keeps each box when the dump is on. The dump uses those boxes. Without the variable, nothing changes.

## Checks

- `find_candidate_dump_tests.rs`: 1 passed.
- The 65 cases of the 3 slow sites (datadog, gnu, rust-docs): 0 errors (18 before).
- Full dump of 4,000 cases: status and top-1 equal to the build-3 run on every reachable case.

## Not tested

- Windows.

## Noticed, not changed

- Ranked find takes 4.52 s on that page without the dump (one run, Linux). Hypothesis: the visible-box pass over every control dominates. To measure.
