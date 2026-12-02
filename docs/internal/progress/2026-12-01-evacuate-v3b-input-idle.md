# Evacuation v3b: idle means no input (2026-12-01)

Track: Teams idle PSS, evacuation step 3b. Earlier step: `2026-12-01-evacuate-v3-idle.md` (#1207). In #1207 any task ended the idle period, and the large realms of Teams run script at least every 10 s, so the idle collection never ran in them. Owner decision (2026-12-01): idle means no user activity, not no script.

Result: the idle collection now moves cells in one large realm of Teams (about 114 MiB live). The move drops the PSS by 36 to 68 MiB at once. The idle-end PSS is 1,013 MiB against 1,032 MiB on the base (mean of 3 against mean of 2). The other large realm (about 149 MiB live) runs script about 49 times a second for the whole idle step, so it never has 2 s with no script, and it never collects. The feature stays off by default (`BARE_EVAC=1`).

## Design

- The idle period of a page starts at its last input or navigation. `Browser::active` holds the time: when the page was made, and at each `Browser::note_input`. Timer, network and message tasks do not end the idle period.
- `Page::after` calls `note_input` for each input. `Page::navigate` and `Page::history_go` call it for a navigation. The dispatches that the page makes itself (the fake mouse move of `Page::rehover`, the `scroll` events of `Page::send_scroll_events`) go through `Page::outcome` and keep the idle period.
- The children of a page share its last input: `Cfg::input` (an `Arc<AtomicU64>`, milliseconds) is shared by the top page, its in-thread child pages and its worker threads. `Kids::input` reads it. A child page that was made later starts its own idle period when it is made.
- The idle collection is due when the idle period is 30 s old (`Realm::evac_idle`) and the realm ran no script from the top for 2 s (`Realm::evac_quiet`). It runs once in each idle period (`Browser::idle_done`), as in #1207. A chat switch starts with an input, so it ends the idle period.
- The gate in `crates/vex`: `Realm::raw_evac_open` sets a flag that the next `raw_collect` takes. `raw_collect` moves cells only with the flag and after `evac_quiet` with no script. No other collection moves cells. The least gain (`evac_min`, 4 MiB, `BARE_EVAC_MIN_KIB`) is the same as in v2.
- #1207 stamped the idle time in `Run::park` for each task. This PR removes that stamp and the `kid_tasks` count.
- `BARE_EVAC_LOG=1` prints `evacidle: idle_ms=… quiet_ms=…` before each idle collection.

Not covered: service workers (`sw_turn`), as in #1207.

## Probe on Teams

- Machine: archMachine, AMD Ryzen 9 5900HX (16 threads). Other sessions ran during the runs.
- Script: `/data/bare-tmp/gc-agent/measure-teams.sh` (load, open a chat, 5 min idle, 3 chat switches). Two runs at a time.
- Binaries: release `bare-drive` of this branch (a6ab45f7) with `BARE_EVAC=1 BARE_EVAC_LOG=1`, and of the base a980118c with evacuation off.
- Switch sum: the step times of lines 12+13, 16+17 and 19+20.
- Pin sources: the `evacsrc:` lines of the move, as in `2026-11-30-evacuate-v2-teams.md`.

| Run    | Idle-end PSS (MiB) | Peak PSS (MiB) | Switch ms (3 switches) | Switch sum (ms) | Idle collections | Moves | PSS step at the move (MiB) | Steps |
| ------ | -----------------: | -------------: | ---------------------- | --------------: | ---------------: | ----: | -------------------------: | ----: |
| on 1   |              1,018 |          1,211 | 4,215 / 1,353 / 914    |           6,483 |                2 |     1 |              1,085 → 1,017 | 21/21 |
| on 2   |              1,010 |          1,156 | 4,292 / 1,528 / 1,394  |           7,214 |                2 |     1 |              1,052 → 1,009 | 21/21 |
| on 3   |              1,011 |          1,081 | 4,873 / 2,900 / 1,969  |           9,742 |                2 |     1 |              1,046 → 1,010 | 21/21 |
| base 1 |              1,033 |          1,078 | 5,038 / 4,029 / 1,482  |          10,548 |                – |     – |                          – | 21/21 |
| base 2 |              1,031 |          1,088 | 5,100 / 4,252 / 3,074  |          12,426 |                – |     – |                          – | 21/21 |

Means: idle-end 1,013 against 1,032 MiB (−19 MiB). Switch sum 7,813 against 11,487 ms. The switch times spread widely in each set, and no cell moves during a switch, so the switch difference is noise (hypothesis).

In each run, one idle collection was in a realm with 1.5 MiB live (no move: under the least gain), and one in the realm with about 114 MiB live:

| Run  | Collected at (s after the last input) | Live (MiB) | Sparse (MiB) | Moved cells (MiB) | Blocks given back (MiB) | Evacuation pause (ms) | Pinned / sparse |
| ---- | ------------------------------------: | ---------: | -----------: | ----------------: | ----------------------: | --------------------: | --------------: |
| on 1 |                                   168 |        112 |          120 |                31 |                     101 |                  70.5 |             16% |
| on 2 |                                   158 |        113 |           76 |                19 |                      63 |                  55.7 |             18% |
| on 3 |                                   127 |        112 |           64 |                14 |                      50 |                  48.4 |             23% |

The collection ran 127 to 168 s after the last input, at the first gap of 2 s with no script in that realm after the 30 s.

### Pin sources at the idle moves

Pinned share of the sparse bytes, by source. "Any": a block with this source among others. "Only": this source alone.

| Source                     |     Any |    Only |
| -------------------------- | ------: | ------: |
| Host trace (`Host::trace`) | 15%–20% | 10%–12% |
| Persistent slot            |  5%–11% |   1%–2% |
| Host owner                 |   0%–1% |      0% |
| Live weak-table key        |   0%–2% |      0% |

At an idle move, the host trace is still the largest source, but the whole pinned share is 16% to 23%, against 35% to 39% at the moves of v2 (gate at 0). Most of the host temporaries of v2 are gone at idle.

### Why the largest realm does not collect

A probe run (not merged, `wait-probe` and `task-probe` patches in `/data/bare-tmp/trim/trim/evacuate-v3b/`) logged the state of each realm every 5 s and each scheduler task.

| Realm (live MiB) | Samples | Longest time since a script run at a sample (ms) | Idle collections |
| ---------------: | ------: | -----------------------------------------------: | ---------------: |
|              149 |      39 |                                               89 |                0 |
|              112 |      37 |                                            7,910 |                1 |
|               18 |       2 |                                            2,529 |                0 |

In the 149 MiB realm, script ran 14,659 times in the idle step (about 49 a second). The scheduler of the busiest page ran a rendering step (`Render`) every 166 ms (median gap) and a message delivery (`Deliver`) every 16 ms (median gap), and many one-shot timers. The driver check `expect js` (every 100 ms) runs through `run_script`, which does not stamp the script time, so the driver does not cause it.

Hypothesis: the 149 MiB realm is a page with a rendering or message loop, and it never has 2 s with no script. The gate of 2 s cannot open there. Options for the owner (not built):

- A shorter quiet time in that realm (for example the gap between two tasks).
- Let the idle collection run between two tasks without a quiet time, as v2 did with the gate at 0, and accept the temporaries of the last task as pins.

### Peak PSS

Peak PSS in the #1207 runs was 1,057 to 1,075 MiB. Runs before (2026-11-30) had 1,206 to 1,288 MiB. The two base runs of this PR (a980118c, evacuation off) gave 1,078 and 1,088 MiB. A run today of the v2 binary of 2026-11-30 (`bare-drive-v2probe`, f57eda55, evacuation off, without `BARE_GCX`) gave 1,111 MiB peak and 1,052 MiB idle. The same binary gave 1,215 to 1,288 MiB on 2026-11-30. So main did not lower the peak: the measure changed. Hypothesis: the Teams data of the profile or of the server changed, or the `BARE_GCX=1` probe of the 2026-11-30 runs raised the peak. In all runs of this PR, the peak is in the idle step (step 9). In run on 1 it was 56 s before the move, so the move did not cause it.

## Cost

Feature off. Base a980118c against a6ab45f7, release examples of each tree.

Vex rows (the change touches `raw_collect` and the realm layout): row minus its zero row (`gc_load`: N = 1), `tools/js/instr.sh` minimum of 3:

| Row                          |   glibc | jemalloc |
| ---------------------------- | ------: | -------: |
| interp_load loopfn 3000000   | +0.000% |  −0.000% |
| interp_load calls 1000000    | −0.000% |  −0.000% |
| interp_load fib 27           | +0.000% |  +0.001% |
| interp_load closures 1000000 | −0.000% |  −0.000% |
| interp_load objects 1000000  | +0.000% |  −0.000% |
| gc_load chain 200000 50      | +0.000% |  +0.004% |
| gc_load tree 200000 50       | −0.000% |  −0.000% |
| heap_load heap 2000000       | −0.000% |  −0.001% |
| heap_load try 2000000        | +0.000% |  −0.002% |
| heap_load task 1000000       | +0.000% |  −0.000% |

Rows of the touched subsystems of `crates/bare` (loader and session), `tools/js/cost_matrix.sh -g 'loader_load|session_load' -a -J`:

| Row                     |   glibc | jemalloc |
| ----------------------- | ------: | -------: |
| loader_load blocking 1  | +0.002% |  +0.006% |
| loader_load blocking 10 | +0.025% |  −0.002% |
| loader_load dynamic 1   | −0.021% |  +0.019% |
| loader_load dynamic 10  | −0.020% |  +0.020% |
| loader_load mixed 1     | −0.010% |  −0.016% |
| loader_load mixed 10    | +0.040% |  −0.002% |
| loader_load modules 1   | −0.010% |  −0.234% |
| loader_load modules 10  | +0.017% |  +0.022% |
| session_load chain 1    | +0.013% |  −0.005% |
| session_load chain 10   | +0.033% |  +0.009% |
| session_load heavy 1    | −0.008% |  +0.001% |
| session_load heavy 10   | +0.008% |  +0.009% |

No row is over the rule. With evacuation off, `idle_collect` and `idle_due` return after one check of the engine, and an input stores one atomic value.

## Tests

- `crates/bare/src/browser_idle_gc_tests.rs` (rewritten for the new rule), 4 tests, idle time 500 ms, quiet time 200 ms:
  - A timer task, also one that the page loop runs, keeps the idle period. An input (`Page::handle`) ends it.
  - Right after a timer callback, the idle collection waits for the quiet time. Then it runs, the gate of the engine accepts it, and cells move. The moved values stay correct. A second collection does not run while the page stays idle.
  - `Page::tick` gives the idle time as its next wake-up, runs the collection at that time, and then gives `None`.
  - `Browser::note_input` sets the shared input time of the children.
- `crates/vex/src/heap_evac_roots_tests.rs`: a host collection moves cells only with `raw_evac_open` and after the quiet time.
- Mutation check: without the quiet time in `Browser::idle_from`, the second test fails. Without `note_input` in `Page::after`, the first test fails.
- `t`: 139 tests pass (`browser_idle_gc_tests`, `browser_tests`, `browser_child_blob_tests`, `browser_loader`, `heap_evac_roots_tests`).

## Not tested

- Windows: `x86_64-pc-windows-gnu` is not installed, so `cargo check` for Windows did not run. The change has no platform code.
- The worker thread path and the in-thread child path of the shared input time have no end-to-end test. Only the stamp of the top page is tested.
- Miri: not run. The change has no unsafe code.
- No journey other than Teams ran with `BARE_EVAC=1`.
- Stage B (the host's values move) is not built. At the idle moves, the host trace pins only 10% to 12% of the sparse bytes alone, so Stage B gives back at most about 6 to 14 MiB in the realm that moves. The 149 MiB realm that does not collect is the larger limit.
