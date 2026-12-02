# Evacuation v3, stage A: a collection at idle (2026-12-01)

Track: Teams idle PSS, evacuation step 3. Earlier steps: `2026-11-30-evacuate-v2.md` (#1197) and `2026-11-30-evacuate-v2-teams.md` (#1198). In v2 the host collected only in the rounds right after a script run, so the 30 s idle gate of `Realm::raw_collect` never opened, and no cell moved on Teams. This PR adds a host collection at idle. It is off by default. `BARE_EVAC=1` turns it on.

Result of the probe: Teams is never idle for 30 s in its large realms. The idle collection ran 2 times in 3 runs, in 2 small realms, and moved no cell. The cut is 0 MiB. Stage B (the host's values move) is not built, because no idle move exists to measure its pins.

## Design

- Each `Browser` has a stamp `quiet`: the last task of its own or the last input. `Run::park` sets it when the run ran a task of this page or a script. The tasks of child pages (`kids_round`) do not set it. `Page::after` sets it for each input.
- The idle period starts at the later of `quiet` and the last script run of the engine (`Realm::raw_evac_idle`, the stamp of the v2 gate). So the gate of `raw_collect` is open when the idle collection runs.
- `Browser::idle_collect` runs one `Browser::collect` when the page was idle for `Realm::evac_idle` (30 s, `BARE_EVAC_IDLE_MS`). It keeps the start of the period in `idle_done`, so it runs once in each idle period. A new task, input or script run starts a new period.
- `Browser::idle_due` gives the time of the next idle collection, or `None` when evacuation is off or the collection of this period ran.
- Wake-up: `Page::tick` runs the idle collection when no work is due, and adds `idle_due` to the time that it gives back. The window loop and the driver sleep until that time. The page on the benchmark clock (`bare_net::vclock`) does not take part: the idle time is wall time. A worker thread (`run_worker`) parks until the earlier of its next timer and `idle_due`. The child pages in the thread of a page collect by the same rule through their parent (`kids_idle_collect`). No thread is added.
- `BARE_EVAC_LOG=1` prints one `evacidle: idle_ms=` line before each idle collection.

Not covered: service workers (`sw_turn`).

## Probe on Teams

- Machine: archMachine, AMD Ryzen 9 5900HX (16 threads). Other sessions ran during the runs.
- Binary: release `bare-drive` of this branch on base a91db14d, built before the early return for evacuation off was added (the same behavior with evacuation on).
- Script: `/data/bare-tmp/gc-agent/measure-teams.sh` (load, open a chat, 5 min idle, 3 chat switches), `BARE_EVAC=1 BARE_EVAC_LOG=1`. Runs 1 and 2 ran at the same time, run 3 alone.
- Switch sum: the step times of lines 12+13, 16+17 and 19+20.

| Run | Idle-end PSS (MiB) | Peak PSS (MiB) | Switch ms (3 switches) | Switch sum (ms) | Idle collections | Moves | Steps |
| --- | -----------------: | -------------: | ---------------------- | --------------: | ---------------: | ----: | ----: |
| 1   |              1,041 |          1,064 | 5,403 / 2,984 / 464    |           8,852 |                0 |     0 | 21/21 |
| 2   |              1,048 |          1,057 | 4,660 / 1,928 / 1,678  |           8,265 |                0 |     0 | 21/21 |
| 3   |              1,046 |          1,075 | 4,578 / 2,880 / 2,163  |           9,620 |                2 |     0 | 21/21 |

The 2 idle collections of run 3 were in realms with 2.9 MiB and 1.5 MiB live. Their sparse blocks were under the least gain (4 MiB), so nothing moved. No pin share at idle moves exists. The PSS numbers are within the spread of main (idle 1,031–1,134 MiB, `design-read-set-memory.md` section 2.1), because nothing moved.

### Why the large realms are never idle

A fourth run with a probe (not merged) logged each gap of 1 s or more between two script runs of a realm (`a_ran`), and between two task runs of a page (`Run::park`). 21/21, idle 1,030 MiB.

| Realm (heap)     |  Gaps ≥ 1 s | Gaps ≥ 5 s | Gaps ≥ 10 s | Longest gap (ms) |
| ---------------- | ----------: | ---------: | ----------: | ---------------: |
| `0x7f38d7b57328` |          71 |          6 |           0 |            9,361 |
| `0x7f38c49d5588` |          42 |         19 |           9 |           30,002 |
| `0x7f38e43c2b08` |          12 |          1 |           0 |            9,549 |
| `0x7f388d34bf28` |           6 |          3 |           2 |           19,451 |
| `0x7f386c040568` |           2 |          1 |           1 |           26,034 |
| 4 more realms    | 1 to 5 each |          0 |           0 |   1,360 to 2,664 |

Hypothesis: the busy realms run timers or message handlers at least every 10 s through the whole idle step. One realm has gaps of 29,996 to 30,002 ms, so a timer of about 30 s ends its idle period just before the gate opens. A gate of "no script for 30 s" does not fit Teams. A shorter idle time gives few more moves: the busiest realm had 6 gaps of 5 s or more in the run.

Options for the next step (not built, for the owner):

- Idle means no input and no navigation for 30 s. Timers and network events still run, and the collection runs between two tasks. With the gate at 0, v2 cut 68 MiB (`2026-11-30-evacuate-v2-teams.md`), with pins at 35% to 39% of the sparse bytes at the moves.
- A short gate (for example 2 s without a script run) after the input idle above, so that a collection does not follow a burst of script at once.

## Cost

Rows of the touched subsystems (loader and session), feature off. Row counts of `tools/js/cost_matrix.sh -g 'loader_load|session_load' -a -J`, minimum of 3, base a91db14d against cf912d9d:

| Row                     |   glibc | jemalloc |
| ----------------------- | ------: | -------: |
| loader_load blocking 1  | +0.011% |  +0.001% |
| loader_load blocking 10 | +0.034% |  −0.045% |
| loader_load dynamic 1   | +0.041% |  +0.006% |
| loader_load dynamic 10  | +0.007% |  +0.019% |
| loader_load mixed 1     | −0.013% |  +0.013% |
| loader_load mixed 10    | +0.007% |  +0.008% |
| loader_load modules 1   | +0.016% |  +0.198% |
| loader_load modules 10  | −0.034% |  −0.006% |
| session_load chain 1    | +0.003% |  +0.004% |
| session_load chain 10   | −0.024% |  −0.025% |
| session_load heavy 1    | −0.011% |  −0.002% |
| session_load heavy 10   | −0.002% |  −0.003% |

No row is over the rule. With evacuation off, `idle_collect` and `idle_due` return after one check of the engine.

## Tests

- `crates/bare/src/browser_idle_gc_tests.rs`, 3 tests, idle time 300 ms:
  - The idle collection does not run before the idle time, and runs after it. A timer callback starts the idle period, and the gate of the engine is open when the collection runs.
  - It runs once in an idle period: no second collection while the page stays idle. A script run starts a new period with its own collection.
  - `Page::tick` gives the idle time as its next wake-up, runs the collection at that time, and then gives `None`.
- Mutation check: without the once-per-period check, 2 of the 3 tests fail.
- `t`: 139 tests pass (`browser_idle_gc_tests`, `browser_tests`, `browser_child_blob_tests`, `browser_worker_import_tests`, `browser_loader`).

## Not tested

- Windows: `cargo check --target x86_64-pc-windows-msvc -p bare` stops in the build script of `stacker` (no MSVC tools on this machine), and the `x86_64-pc-windows-gnu` target is not installed. The change has no platform code.
- The worker thread path and the child page path have no test of their own. On Teams, the idle collection ran in 2 small realms only.
- Miri: not run. The change has no unsafe code.
- No journey other than Teams ran with `BARE_EVAC=1`.
