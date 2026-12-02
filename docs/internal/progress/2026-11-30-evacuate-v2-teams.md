# Evacuation v2: Teams (2026-11-30)

Track: Teams idle PSS, evacuation step 2, stage C. Stages A and B: `2026-11-30-evacuate-v2.md` (#1197). Result: a STOP. With the 30 s idle gate, no cell moves on Teams. With the gate at 0, v2 cuts the idle PSS by 68 MiB (mean of 3), under the bar of 100 MiB, and the pins still hold 35% to 39% of the sparse bytes at the moves (STOP line: 30%). The default stays off.

This PR also fixes the idle gate (an empty microtask checkpoint no longer counts as a script run) and a cold-block test that #1197 broke.

## Method

- Machine: archMachine, AMD Ryzen 9 5900HX (16 threads). Other sessions ran during the runs.
- Binaries: release `bare-drive` of f57eda55 (stages A and B) with the probe `/data/bare-tmp/trim/gcx-probe.patch`, its loops widened to the atom lists (measurement only, not merged). The gate runs add a probe that logs the idle time at each host collection (`evacgate:`) and reads `BARE_EVAC_IDLE_MS`.
- Script: `/data/bare-tmp/gc-agent/measure-teams.sh` (load, open a chat, 5 min idle, 3 chat switches). Runs went in pairs, on and off at the same time, on one binary per pair set. All runs had `BARE_GCX=1`. The on runs had `BARE_EVAC=1 BARE_EVAC_LOG=1`.
- Switch time: the sum of the step times of lines 12+13, 16+17 and 19+20 of the step file.
- Heap resident − live: the sum over all heaps at the idle end (`gcx.py`).
- Evacuation pause: the `us` field of the `evac:` lines. Collection pause: the `us` field of the `gcx:` lines (the whole host collection, with the move).
- Pin sources: the `evacsrc:` lines (the kept sparse blocks by source mask), `/data/bare-tmp/trim/trim/evacuate-v2/pinan2.py`.

## The 30 s gate (as built in #1197)

| Run   | Idle-end PSS (MiB) | Peak PSS (MiB) | Resident − live (MiB) | Switch sum (ms) | Moves | Steps |
| ----- | -----------------: | -------------: | --------------------: | --------------: | ----: | ----: |
| on 1  |              1,076 |          1,218 |                   255 |           8,919 |     0 | 21/21 |
| off 1 |              1,092 |          1,288 |                   268 |           8,856 |     – | 21/21 |
| on 2  |              1,079 |          1,220 |                   209 |           9,300 |     0 | 21/21 |
| off 2 |              1,081 |          1,248 |                   271 |           9,918 |     – | 21/21 |
| on 3  |              1,091 |          1,237 |                   254 |           6,281 |     0 | 21/21 |
| off 3 |              1,076 |          1,215 |                   244 |           7,867 |     – | 21/21 |

No cell moved, so the on and off differences are noise. Means: idle 1,082 against 1,083 MiB.

Cause, from the gate probe: at each of about 700 host collections per run, the last script run was 0 to 4 ms before. `drain_microtasks` stamped the time also for an empty checkpoint, and the host runs a checkpoint after each task. This PR stamps only a checkpoint that ran a job. One run with that fix (gate 30 s): 21/21, 1,073 MiB idle, 692 host collections, idle time at a collection 0 ms (p50) and 27 ms (max), no move. The host collects only in the rounds right after script runs, so a gate that `raw_collect` checks cannot see 30 s of idle. A real idle move needs a collection that the host runs on an idle timer (`crates/bare`).

## The mechanism with the gate at 0 (`BARE_EVAC_IDLE_MS=0`, probe)

| Run   | Idle-end PSS (MiB) | Peak PSS (MiB) | Resident − live (MiB) | Switch ms (3 switches) | Switch sum (ms) | Steps |
| ----- | -----------------: | -------------: | --------------------: | ---------------------- | --------------: | ----: |
| on 1  |              1,016 |          1,251 |                   188 | 505 / 4,758 / 879      |           6,142 | 21/21 |
| off 1 |              1,079 |          1,248 |                   214 | 501 / 5,486 / 2,151    |           8,138 | 21/21 |
| on 2  |              1,006 |          1,253 |                   189 | 673 / 5,601 / 1,984    |           8,258 | 21/21 |
| off 2 |              1,073 |          1,222 |                   251 | 513 / 5,750 / 2,022    |           8,285 | 21/21 |
| on 3  |                961 |          1,186 |                   167 | 494 / 4,767 / 3,048    |           8,310 | 21/21 |
| off 3 |              1,034 |          1,147 |                   211 | 490 / 5,474 / 2,808    |           8,772 | 21/21 |

Means: idle 994 against 1,062 MiB (−68 MiB; the pairs give −63, −67 and −73). Peak 1,230 against 1,206 MiB. Resident − live 181 against 225 MiB. Switch sum 7,570 against 8,398 ms (−828 ms). v1 had the same cut (−69 MiB) and slower switches (+1,582 ms): keeping the inline caches removed the switch cost, but the cut did not grow.

| Run  | Host collections | With a move | Moved (MiB) | Freed (MiB) | Evac pause p50 (ms) | Evac pause max (ms) | Collection max (ms) | Pinned / sparse at the moves |
| ---- | ---------------: | ----------: | ----------: | ----------: | ------------------: | ------------------: | ------------------: | ---------------------------: |
| on 1 |              698 |          36 |         122 |         569 |                29.3 |                94.7 |                 272 |                          36% |
| on 2 |              736 |          34 |         111 |         544 |                28.8 |                97.1 |                 273 |                          35% |
| on 3 |              693 |          36 |         128 |         607 |                31.3 |                94.1 |                 284 |                          39% |

The off runs had a collection max of 189 to 201 ms. Over all host collections with at least 4 MiB of sparse blocks, 78% to 85% of the sparse bytes stay pinned.

Atom blocks, at the last `evac:` line of each of the 8 heaps: 105 to 106 blocks, 3.3 to 3.4 MiB resident, 3.0 MiB live. The atom blocks cost 0.3 to 0.4 MiB over their live bytes (STOP line: 10 MiB).

### What still pins the blocks

Pinned share of the sparse bytes by source, runs on 1 to 3. "Any": a block with this source among others. "Only": this source alone.

| Source (kept)              | At the moves, any | At the moves, only | All collections, any | All collections, only |
| -------------------------- | ----------------: | -----------------: | -------------------: | --------------------: |
| Host trace (`Host::trace`) |         26% – 29% |          11% – 13% |            71% – 80% |             42% – 45% |
| Persistent slot            |         13% – 15% |            1% – 2% |            29% – 34% |               3% – 5% |
| Live weak-table key        |         12% – 15% |            5% – 7% |             9% – 11% |               1% – 2% |
| Host owner                 |           6% – 7% |                 0% |              7% – 9% |                    0% |
| Prototype of a live shape  |                1% |                 0% |                   1% |                    0% |
| Atom in an ordinary block  |                0% |                 0% |                   0% |                    0% |

The sources that v2 fixes by address (stack, realm, promise, weak holder) no longer keep a block. The atoms no longer pin. The host sources of `crates/bare` are now the main pins.

## The bars

| Bar                                       | Result                                  | Pass |
| ----------------------------------------- | --------------------------------------- | ---- |
| Net idle cut ≥ 100 MiB (mean of 3)        | 0 MiB (30 s gate); 68 MiB (gate at 0)   | no   |
| Chat switch not slower than 100 ms (mean) | −828 ms (gate at 0)                     | yes  |
| No pause over 300 ms                      | max 97 ms evacuation, 284 ms collection | yes  |
| 21/21 in all runs                         | 21/21 in all 13                         | yes  |
| STOP: pins over 30% of sparse bytes       | 35% to 39% at the moves                 | STOP |
| STOP: atom blocks over 10 MiB             | 0.3 to 0.4 MiB over live                | no   |

The default stays off.

## Next options (not built)

- Host traces: let `crates/bare` give its traced values by address (`Tracer` slots that the engine can rewrite), so that a host trace does not pin. Hypothesis: this is the largest lever. Host traces are on 26% to 29% of the sparse bytes at the moves and the only pin on 11% to 13%.
- Persistent slots and owners: `crates/bare` reads them through the engine each time instead of keeping `NV` copies.
- Idle: the host runs a collection on an idle timer (no task for 30 s), and that collection may move cells.

## Tests

- `crates/vex/src/heap_evac_idle_tests.rs`: an empty microtask checkpoint keeps the idle time, and a checkpoint that runs a job resets it. The test failed before the fix ("an empty checkpoint reset the idle time") and passes after it.
- `heap_cold_tests.rs`: `a_block_with_a_weak_table_or_an_atom_is_never_armed` failed on main since #1197. `Heap::arm` looked for the block in the ordinary lists only, so an atom block gave `NotReady`, not `Excluded`. The `t` run of #1197 did not select this file. `Heap::arm` now looks in every list and refuses a block of fixed cells with `Excluded`.
- `t`: the heap tests pass (35). The tests of the other files that #1197 changed pass too (15 files, 284 tests: roots, compile, gc, string, script, blob, promise, api, api_host, api_clone, interp_rt and interp).

## Cost of the fixes

The cost rows of `2026-11-30-evacuate-v2.md` (row minus its zero row, `tools/js/instr.sh` minimum of 3, both allocators), base c40535f4 against this branch: every `interp_load`, `gc_load`, `heap_load`, `string_load atom` and `js2_parse_load` row is within ±0.002%.

## Not tested

- Windows and macOS: no run.
- Only Teams was measured. No other journey ran with `BARE_EVAC=1`.
- The gate fix was measured in one Teams run only.
