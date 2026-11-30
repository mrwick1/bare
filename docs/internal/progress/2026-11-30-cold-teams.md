# Cold heap blocks: the policy and the Teams result (2026-11-30)

Track: Teams idle PSS toward 450 MiB (`design-read-set-memory.md` 4.3), tier 3, stage B. Stage A (the mechanism) is in `2026-11-30-cold-blocks.md` (PR #1190).

Result: one kill bar fails. The net cut at idle is about 61 MiB, and the bar is 100 MiB. The feature stays off by default. `BARE_COLD=1` turns on the mechanism and the policy.

## Change

- `Heap::cold_tick(shapes, max)` (`heap.rs`) is one step of the policy. First it evicts each block that the last tick armed and that no touch made hot. Then it arms the blocks that wait for their sweep, except the blocks that a touch made hot since the last tick, up to `max` bytes of blocks. A collection clears the free lists, so no armed block is an allocation block.
- `Heap::rejoin_touched` records each block that a touch made hot, for the next tick.
- `Realm::collect` (`interp_rt.rs`) calls the tick after `release_free_pages`, at most once per 30 s per realm, with `max` = 64 MiB. It runs only when `BARE_COLD=1` installed the handler.
- `BARE_COLD_LOG=1` prints one line per tick to stderr: the time, the evicted and armed counts, the armed and cold blocks of the realm, the summary bytes, and the process-wide touch and restore counts.

## Teams

Machine: archMachine, AMD Ryzen 9 5900HX, load average 0.6 to 1.3 for runs 2 to 6 and 5.3 at the start of run 1. Binary: release `bare-drive` of this branch (base main `455a7f79`), one binary for both modes. Script: `/data/bare-tmp/gc-agent/measure-teams.sh` (load, open a chat, 5 min idle, 3 chat switches). Order: off, on, on, off, on, off. Each run passed 21 of 21 steps.

| Mode  | Idle-end PSS (MiB) | Peak PSS (MiB) | Switch ms (L12+13, L16+17, L19+20) | Switch sum (ms) |
| ----- | ------------------ | -------------- | ---------------------------------- | --------------: |
| off 1 | 1,034              | 1,091          | 5,702, 2,257, 290                  |           8,250 |
| off 2 | 1,030              | 1,090          | 5,437, 1,479, 1,982                |           8,898 |
| off 3 | 1,015              | 1,078          | 5,611, 2,126, 978                  |           8,715 |
| on 1  | 960                | 1,123          | 5,042, 3,210, 566                  |           8,817 |
| on 2  | 964                | 1,106          | 5,844, 2,300, 330                  |           8,473 |
| on 3  | 973                | 1,164          | 5,536, 2,259, 345                  |           8,141 |

- Idle-end PSS: off mean 1,026 MiB (spread 1,015 to 1,034), on mean 966 MiB (spread 960 to 973). Net cut: about 61 MiB.
- Peak PSS: off mean 1,086 MiB, on mean 1,131 MiB, so about 45 MiB higher with the feature on.
- Chat switch: the sums overlap (off 8,250 to 8,898 ms, on 8,141 to 8,817 ms). On run 1, switch 2 is 953 ms slower than off run 1. Runs 2 and 3 do not show this, and the off runs alone vary by 1,700 ms on switch 3. No switch is slower by more than 300 ms in a consistent way.
- Restores (cold blocks read back from the spill file) during the idle window (from 60 s after the idle start to its end, `BARE_COLD_LOG` lines): 1.05, 0.69 and 1.51 per second. Touches (armed blocks made hot, no file read): 4.4, 7.2 and 4.3 per second. Restores during the 3 switches: 1,124, 356 and 299.
- Cold blocks in the main realm, highest count per run: 2,566, 2,082 and 2,289 (160, 130 and 143 MiB of block address range). Summaries: about 7 MiB.
- `EFAULT`, `os error 14` or `Bad address`: none in the output or stderr of the on runs.

## Kill bars

| Bar                                    | Result                               | Pass        |
| -------------------------------------- | ------------------------------------ | ----------- |
| Restore of one block, p50 under 100 µs | 19.9 to 27.4 µs (stage A microbench) | yes         |
| No host path with `EFAULT`             | none seen                            | yes         |
| Net cut at idle of 100 MiB or more     | about 61 MiB                         | no          |
| Chat switch not over 300 ms slower     | sums overlap; no consistent slowdown | yes (noisy) |
| Idle restores not over 20 blocks/s     | 0.69 to 1.51 per second              | yes         |

The cut bar fails, so the feature is not turned on by default.

Hypotheses for the small cut (not verified):

- Page 0 of each cold block stays in RAM, because it holds the header and the mark bits. That is about 9 MiB for 2,300 blocks.
- `release_free_pages` already gave back the free pages of sparse blocks before the arm, so these pages save nothing when the block goes cold.
- The summaries (about 7 MiB) and the restored blocks offset part of the gain.
- The higher peak may come from the restores during the switches, and from the summary vectors made at each tick.

## Cost rows

Feature off. Row minus its zero row, `tools/js/instr.sh` minimum of 3. Base: the stage A binaries (commit `e0d08c33`; `crates/vex` and `crates/os` are the same as main `455a7f79`).

| Row                          |   glibc | jemalloc |
| ---------------------------- | ------: | -------: |
| interp_load loopfn 3000000   | ±0.000% |  ±0.000% |
| interp_load calls 1000000    | ±0.000% |  ±0.000% |
| interp_load fib 27           | ±0.000% |  ±0.000% |
| interp_load closures 1000000 | ±0.000% |  ±0.000% |
| interp_load objects 1000000  | ±0.000% |  ±0.000% |
| gc_load chain 200000 50      | ±0.000% |  +0.010% |
| gc_load tree 200000 50       | ±0.000% |  ±0.000% |
| heap_load heap 2000000       | −0.003% |  −0.004% |
| heap_load try 2000000        | −0.005% |  −0.005% |
| heap_load task 1000000       | ±0.000% |  −0.001% |

## Tests

- `heap_cold_tests.rs`: new test `a_tick_evicts_what_the_last_tick_armed_and_skips_touched_blocks`. It checks the byte cap, the eviction at the next tick, and that a touched block is not armed again at the next tick. It passed 10 of 10 runs.
- `t`: 31 tests pass (vex `heap::` 26, `interp_rt` 5).

## Not tested

- Windows and macOS: nothing ran there. `cargo check -p bare-vex` for `x86_64-pc-windows-msvc` fails in the build script of `stacker` on this machine (no MSVC C compiler).
- Other journeys than Teams.
- Other values of the tick period (30 s) and of the cap (64 MiB).
