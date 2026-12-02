# Idle settle collect (2026-11-29)

Cause: `2026-11-29-ram-working-set-e0.md`. At idle, Teams makes a turn with a task about every second. Each such turn ended with a full collection of the page heap (about 61 ms, 103–131 MiB of live cells).

## What changed

- `browser_loader.rs`, end of `Run::resume`: the collect after a settled turn that ran a task now also needs `Browser::collect_due()`. That is the heap trigger (`Heap::due`), the external-bytes rule, the event count and the DOM arena growth. Before, it collected after every such turn.
- A turn that does not grow the heap no longer marks the live cells. The rounds still collect on their own rule (`browser_loader.rs`, every 32 rounds or `collect_due`). An allocation inside a task still collects at the task limit.
- This is a policy change only. The collector is the same. The design of a collector that does not walk old cells is in `../design-gc-generations.md`.
- The collect has the guard `self.slice.is_none()`: a live session sets `slice`, so it does not run this collect. `bare-drive` ran it (the probe saw 575 calls from this line in one run), so the drive path is affected. Hypothesis: the windowed browser is live and is not affected. Not checked.

## Measurements

- Machine: archMachine (Ryzen 9 5900HX, 16 threads, 30 GiB), shared with other sessions. A second session ran its own A/B at the same time, so wall times are not reliable. Process CPU and PSS are used.
- Binaries: release `bare-drive` of main `1348c3f3` (base) and of this branch (new). Both carry a temporary probe in `Browser::collect` that prints the call site and the wall time of each collection. The probe is not in the PR. A collection of 20 ms or more counts as a page-heap collection (the probe cannot read the heap size: `h_stats` returns zeros in `eng_new.rs`).
- Teams: `teams-t13.steps` (open, wait for the chat list, open a chat, 10 min idle, three chat switches), profile `teams-gc-agent` restored from one copy before each run, `sw.bin` removed. 3 runs per arm, one after the other, all `ok:true`. PSS and CPU of the process every 100 ms. Idle window: from the end of the step `timeout 700000` to the end of the 600 s wait. Idle PSS: mean of the last 10 s of the window.
- Public journeys: the 48 journeys of `tools/drive/public`, live sites, each with a 20 s idle tail (the method of `2026-11-29-heap-page-release.md`: PSS every 100 ms, peak = largest sample, idle = mean of the last 10 s). 3 runs per arm, 4 journeys at a time. The table gives the sum over the journeys of the median of the 3 runs. `curl-se-home`, `duckduckgo-html-search` (they fail on main) and `rust-book-chapters` (one run of the new arm failed on the network, exit 1) are left out. 45 journeys.

### Teams, 10 min idle

| Item                                            | Base (3 runs)       | New (3 runs)        | Change                |
| ----------------------------------------------- | ------------------- | ------------------- | --------------------- |
| Page-heap collections in the idle               | 393, 402, 408       | 0, 0, 1             | about 400 times fewer |
| All collections in the whole run                | 584, 617, 658       | 11, 11, 10          | about 57 times fewer  |
| Wall time of the idle page-heap collections (s) | 24.1, 24.4, 24.2    | 0, 0, 0.15          |                       |
| Idle CPU (cores)                                | 0.091, 0.091, 0.094 | 0.057, 0.058, 0.057 | −37%                  |
| CPU of the whole run (s)                        | 100.2, 100.1, 106.6 | 77.9, 77.4, 78.9    | −22% (median)         |
| Idle PSS (MiB), median (spread)                 | 1,291.4 (10.1)      | 1,328.9 (5.1)       | +37.4 (+2.9%)         |
| Peak PSS (MiB), median (spread)                 | 1,351.4 (11.6)      | 1,409.1 (11.4)      | +57.7 (+4.3%)         |

- All idle collections of the base came from `browser_loader.rs:1701`. The one idle page-heap collection of the new arm came from the rounds (`browser_loader.rs:1944`).
- PSS rises because garbage now stays until the heap trigger (about 80 MiB of growth at this live size) instead of until the next turn. The gap opens during the 10 min: at +60 s the arms are equal (about 1,015 MiB), at +300 s the new arm is 40–50 MiB higher, at the end 37 MiB higher. (Teams keeps loading during the "idle": PSS grows from about 700 to 1,300 MiB in both arms.)
- Chat switches (click plus the editor visible, ms), runs 0/1/2: base 3,222 / 4,715 / 4,687 (first), 2,557 / 2,467 / 5,743 (second), 1,229 / 2,365 / 2,790 (third); new 4,317 / 4,259 / 3,326, 2,500 / 2,466 / 4,656, 1,555 / 1,774 / 2,814. The spread inside one arm is as large as the difference. No change can be claimed.

### Public journeys (45 journeys, 3 runs)

| Item                                    |    Base |     New |            Change |
| --------------------------------------- | ------: | ------: | ----------------: |
| Idle PSS (MiB, sum of medians)          | 1,463.2 | 1,487.1 |    +23.8 (+1.63%) |
| Peak PSS (MiB, sum of medians)          | 1,547.7 | 1,564.7 |    +17.0 (+1.10%) |
| Idle PSS, 37 steady journeys            |   782.2 |   785.8 |     +3.6 (+0.46%) |
| Peak PSS, 37 steady journeys            |   838.1 |   842.1 |     +4.0 (+0.48%) |
| Collections, whole run (sum of medians) |      97 |      37 |              −62% |
| Process CPU (s, sum of medians)         |    20.4 |    22.4 | +9.6% (see below) |

- "Steady": the journeys whose 3 runs spread by 5 MiB or less in both arms (37 of 45).
- The journeys with the largest idle rise: python-docs-search 70.7 → 103.7 MiB (runs 66.0, 93.7, 70.7 and 103.7, 102.3, 107.6), python-org-docs-link 22.2 → 34.9 (18.3, 28.2, 22.2 and 34.9, 39.9, 29.2), devto-home 45.0 → 47.4, craigslist-home 111.1 → 115.0. The base runs of the first two already spread by 28 and 10 MiB.
- Gate (brief): idle and peak PSS of the public journeys grow by no more than 2%. Result: +1.63% and +1.10%. Passed. No tuning was needed.
- CPU: the sum of the process CPU grew 9.6% (steady journeys: +12.7%, 9.3 → 10.4 s). The collections fell by 62%, and the change cannot add work to a journey. I did not find the cause. Hypothesis: load from other sessions during the new arm (the two arms ran one after the other, not interleaved). Instruction counts were not taken (no replay corpus on this machine). Do not read the CPU row as a result.

## Cost rows

Rows of the touched subsystem: `loader_load` and `session_load` of `tools/js/cost_rows.txt`, `tools/js/cost_matrix.sh -a -g 'loader_load|session_load'`. Base: main `1348c3f3`. New: this branch. `perf stat -e instructions:u`, minimum of 3 runs, glibc. The rule is +0.5% under both allocators. No row passed +0.5% under glibc, so jemalloc did not run.

| Row                         |      Base |       New |   Change |
| --------------------------- | --------: | --------: | -------: |
| `loader_load blocking 1`    |   8,035,967 |   8,033,229 | −0.034% |
| `loader_load blocking 10`   |  37,660,175 |  37,659,235 | −0.002% |
| `loader_load dynamic 1`     |  11,859,611 |  11,861,448 | +0.015% |
| `loader_load dynamic 10`    |  75,474,679 |  75,512,692 | +0.050% |
| `loader_load mixed 1`       |  11,618,970 |  11,620,482 | +0.013% |
| `loader_load mixed 10`      |  72,965,986 |  72,982,513 | +0.023% |
| `loader_load modules 1`     |   8,640,486 |   8,639,246 | −0.014% |
| `loader_load modules 10`    |  30,291,480 |  30,284,198 | −0.024% |
| `session_load chain 1`      |   4,028,367 |   4,028,810 | +0.011% |
| `session_load chain 10`     |  30,023,871 |  30,024,242 | +0.001% |
| `session_load heavy 1`      |  12,953,081 |  12,952,671 | −0.003% |
| `session_load heavy 10`     | 119,161,880 | 119,157,940 | −0.003% |

All 12 rows are within the rule. The rows do not run `resume_page`, so they show only that the build did not change (hypothesis).

## Tests

- New: `browser_loader_settle_gc_tests.rs`, two tests. A turn that ran a click on a heap that did not grow makes at most 1 collection in 20 turns (before the change: 20 of 20, the test failed). A turn that grew the heap past the trigger still collects (it passed before and after).
- `browser_loader_tests.rs`: `server`, `make` and `load` are `pub(crate)` for the new test file.
- `t` (5 test files of `browser_loader`): pass, except two tests that also fail on main without this change: `browser_loader::sheets_tests::a_media_that_turns_a_link_on_in_the_same_task_stops_the_page` and `a_sheet_that_a_script_adds_is_loaded_at_the_next_boundary_and_not_inside_the_read` (both give `Settled` where the test expects `Fatal::Unsupported`). Not fixed here.
- test262: no engine change, so no new counts.

## Not tested

- The windowed browser (hypothesis: it does not run this collect).
- Outlook and WhatsApp.
- A collect at the end of page load: the changed line is in `resume`, not in the load path, so this was not tried. The extra PSS on Teams opens during the idle, not at the end of the load (PSS at the first idle sample is equal in both arms within 20 MiB).
- A lower trigger for the settle collect (for example half of the heap limit) would cut the PSS rise on Teams. Not tried: the public gate passed.
- Windows and macOS.
