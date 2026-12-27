# A read does not wait again for what it already waited for

Fixes two costs that the hunt of `w2-sessions` found in `bare-mcp` (report sections 1 and 3).

## Problem

1. `snap::settle` ran before each `snapshot`, `find`, `read`, `links` and after each `act`. It had no memory. A page with one `fetch`
   that never gets a reply held each call for 2 s. A page with a loop of `setTimeout` under 16 ms held each call for 300 ms. A page with a long
   poll has such a request all the time, so ten calls took 20 s.
2. `outline` scanned a run of 8 or more links with no ref above it again for each link of the run, and searched the row above for each row.
   8000 links in the body took 500 ms for the first snapshot.

## Cause

1. `settle` bounded the wait by the age of the call, not by the age of what it waited for.
2. A run with no `root` set `end = i + 1`, so the next row built the same run again. `rev().find` ran for every row.

## Design

1. `Page::patience` (`crates/bare/src/page.rs`) keeps, for the document of now:
   - `fetches`: the start of the last settle that waited out its 2 s for a request. A request queued before that time had its wait.
     `settle` counts only requests queued after it (`Browser::fetches_since`, which exists). A new request, also one that a click starts,
     gets its full 2 s. A request that is younger than 5 s (`STUCK`) still holds the next settle too, so a reply after 3 s shows in the second
     read, as before. If an old request gets its reply, its tasks run in the next tick, as before. A read that starts while the reply is
     still on its way does not wait for it: the next read shows it.
   - `looped`: the state (`acts`, timers, ports) at the end of the last settle that waited out its 300 ms for timers. While the state is
     the same, a due timer does not hold the next settle. The timers must have held the settle alone for 300 ms: a chain that starts after a
     slow reply keeps its own wait. `acts` is counted in `Page::after_action`, which each driver action calls. A new
     timer, a new port, an action or a new document gives a new wait. The engine rule for quiet loops (`blocks_settle`, `Sched::skips`)
     stays. It cannot judge a timer under 16 ms (`RECURRING_MIN_MS`), because a chain of short timers can build the page, so the bound is
     the way to tell a chain from a loop.
   - A new document (`Page::generation`) clears both. A child frame does not settle (`frame_path`). A popup tab is its own `Page`.
2. `outline` keeps the rows above `i` that no later row of the same or a lower depth hides (a stack, one push for each run). The nearest row of a
   lower depth is the top. The root is read only for a run of `FOLD` links. A run that is not folded gives its rows in one go.
   Each row of such a run has the same root, so none of them can fold. Work: O(rows).

Rejected: a stable id for each request with a table of ids that had their wait. It needs a table and a clean-up. The start time of the
settle gives the same answer with one value.

`bare-drive` step files do not call `snap::settle` (`run.rs` has its own `settle` with its own bounds), except `diagnose`. A run with a seed or
a virtual clock is not changed.

## Measure

Machine: archMachine (Ryzen 9 5900HX), shared with other builds (wall time is an upper bound, and the wait rows are
timers). Baseline `2b0c4784`, new binary from this branch. Pages in `~/.cache/10wh/fix/read-settle/`. 3 runs each.

| Case | Before | After |
|---|---|---|
| `a.html`, read (control) | 0.1 to 0.3 ms | 0.2 ms |
| `hang.html`, read, request older than 5 s | 2,010 to 2,012 ms | 0.2 to 0.9 ms |
| `hang.html`, snapshot, request older than 5 s | 2,010 ms | 0.2 to 0.6 ms |
| `t_to10.html` (10 ms `setTimeout` loop), read | 304.7 to 304.9 ms | 0.2 to 0.3 ms |
| `flat2000.html`, first snapshot | 64 to 68 ms | 5 ms |
| `flat8000.html`, first snapshot | 809 to 912 ms | 17 to 18 ms |
| `flat8000.html`, first snapshot, 25 % CPU quota (see below) | 484 to 485 ms | 10 to 12 ms |

Journey of 10 calls (snapshot, act, read, snapshot, act, read, find, links, snapshot, read), total time:

| Page | Before | After |
|---|---|---|
| `hang.html` (one request, no reply) | 20,127 to 20,154 ms | 4,954 to 4,970 ms (2 runs; the first three calls wait until the request is 5 s old, later calls take 0 to 16 ms) |
| `list.html` (a click loads 20 items after 300 ms) | 614 to 634 ms | 613 to 634 ms (same: the click waits for its request) |
| `a.html` | 8 to 10 ms | 7 to 9 ms |
| `t_to10.html` | 3,052 to 3,060 ms | 927 to 941 ms |

The rows above the journey table are from the version before the 5 s rule. The journey rows of `hang.html`, `list.html` and `t_to10.html` and the first
snapshots of the flat pages were measured again on the final version (flat8000: 472 to 476 ms -> 10 to 12 ms on a quieter machine).

Calls in the first 5 s of a request still pay up to 2 s each: the decision "Stable roles and names for find and snapshot" stays. In `t_to10`, the first snapshot and the
two acts still wait 300 ms each, because an act gives the loop a new wait.

The CPU quota row: `systemd-run --scope -p CPUQuota=25%` wrapped the Python client. `bare-mcp` starts inside the `cap` scope of the
cage, so it is not confirmed that the quota applied to it.

## Tests

- `crates/drive/tests/settle_patience_tests.rs` (15 tests, loopback server that holds a reply until the test opens a gate): a request with no
  reply holds the first read and no later read; a new request gets its full wait; a click request fills a list while an old request hangs;
  a reply after the wait shows in the next read; reload and a new address give the full wait again; loops of 4, 10 and 19 ms with and
  without DOM changes; a chain of 5 timers of 15 ms builds the page before the read; a chain that a click starts after a loop held a read;
  an action and a new document give the loop a new wait. All pass.
- Old code: the tests for what must not change (`a_chain_of_short_timers_builds_the_page_before_the_read`,
  `a_reply_that_comes_after_the_wait_shows_in_the_next_read`) pass there. The tests that assert a fast later read fail there, as they
  must. The reload test fails on old code at its first fast-read check. The click test fails there at its time check (2.0 s, the old request
  holds the settle), before its check of the list.
- `crates/drive/src/snap_outline_tests.rs` (4 tests): the old `outline` is kept as the reference. 400 rounds of random rows (depths, refs,
  changed marks, runs of 0 to 50 links, with and without `mark` and `fold`) give the same lines and spans. The step count grows in step
  with the links (16,000 links, with and without a root) and with the runs (many runs of 8 links between buttons).
- `t` for the changed files.

## Not tested

- A page with a `fetch` of a child frame or a worker. `settle` returns at once for a child page, as before.
- Instruction counts and peak memory: the change adds one `sched_stats` read and one `fetches_since` per tick of a settle. The
  cost gate rows were not run.
- A real site with a long poll. A timer loop that a script starts in `eval` is covered only by the timer count in the state.
- Windows and macOS.

## Noticed, not changed

- After the first wait, a read that starts while an old request's reply is on its way shows the old page; the next read shows the new one.
- The `act` path in `crates/mcp/src/main.rs` still calls `settle` after a tick when a request is open. It is now cheap.
