# Idle timers: a settled turn does not walk the tasks

## Problem

Each settled turn walks every task of the scheduler. It fills the idle fields of the page result:
`idle_timers`, `idle_frames` and `idle_callbacks`. A page with many pending timers pays for each one at each turn.

## Cause

`Browser::idle_left` (`crates/bare/src/browser_scheduler.rs`) loops over all tasks and looks each timer up.
It runs at the two settled stops: `run_page` and `resume_page` (`crates/bare/src/browser_loader.rs`).
No product code reads the three fields. Only the tests read them.

## Design

- `PageLimits::report_idle` (default `false`). When it is `true`, a settled stop fills the three fields.
  When it is `false`, the stop walks no task.
- Rejected: remove the three fields and call `idle_left` from the tests. The tests read the result of
  `Session::run`, which does not keep the browser, so they could not reach it.
- No cache.

Behavior change: a caller that reads the three fields must set `report_idle`. No caller in this repo does.

## Measurements

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Build: release, frame pointers, symbols.
Base: commit 2b0c4784. New: commit fa1be82f (this branch).

### Per-turn repro (`bare-mcp`, 12 s, `instructions:u` per second, 3 runs)

Page: N timers of one hour and `setInterval(() => {}, 16)`.

| N      | base (min / median / max)            | new (min / median / max)       |
|--------|--------------------------------------|--------------------------------|
| 0      | 4.12 M / 4.13 M / 4.13 M             | 4.06 M / 4.09 M / 4.10 M       |
| 100    | 5.56 M / 5.56 M / 5.58 M             | 4.13 M / 4.16 M / 4.16 M       |
| 1,000  | 18.18 M / 18.25 M / 18.35 M          | 4.12 M / 4.15 M / 4.15 M       |
| 5,000  | 72.95 M / 73.74 M / 74.04 M          | 4.14 M / 4.15 M / 4.16 M       |
| 20,000 | 287.22 M / 288.03 M / 288.37 M       | 4.15 M / 4.18 M / 4.18 M       |

The new column is flat. Base grows with N.

A second run by the reviewer (8 s, 3 runs) gave 144.3 M / 4.17 M at 10,000 timers and 5.61 M / 4.16 M at 100 (medians).

### One load (`bare --run`, `instructions:u`, 3 runs)

| N      | base     | new      | change |
|--------|----------|----------|--------|
| 0      | 4.307 M  | 4.306 M  | 0 %    |
| 100    | 4.616 M  | 4.593 M  | -0.5 % |
| 1,000  | 7.603 M  | 7.374 M  | -3.0 % |
| 5,000  | 21.81 M  | 20.67 M  | -5.3 % |
| 20,000 | 72.57 M  | 67.98 M  | -6.3 % |

Spread: at most 0.3 % within a row. A single load settles once, so it walks the tasks once.

### Cost rows (`tools/js/cost_matrix.sh -a -g 'scheduler_load|session_load'`, glibc)

Nine rows. Largest change: `session_load chain 10` +0.042 %. Largest drop: `session_load chain 1` -0.065 %.
No row is over the +0.5 % limit. jemalloc did not run: no row was over the limit.

## Tests

- `browser_scheduler_idle_tests::a_live_turn_does_not_visit_1000_pending_timers`: a page with 1,000 timers and
  the default limits visits no task in `idle_left`. Fails on base (1,000 visits).
- `browser_scheduler_idle_tests::a_reported_turn_visits_the_1000_pending_timers`: the same page with
  `report_idle` visits at least 1,000 tasks.
- `browser_settle_tests` (28 tests) set `report_idle` in their config and pass with the same facts.

## Not tested

- Wall time and the slow-device case. The claim is instructions only.
- A resume that settles (`resume_page` path). The same flag gates it; no test covers it.
- Other test files that read the fields: none found.
- The full suite. Only the tests named above ran.
