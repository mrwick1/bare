# Teams idle memory after the memory stack: diagnosis for a target under 450 MiB (2026-12-17)

Probe branch `probe/sub450-diag` (`113f535d`, then one more probe commit). The probe code does not ship. Base: `origin/main` `b022fcb4`.
Machine: archMachine. Binary: `--profile profiling` `bare-drive` with frame pointers. Journey: `teams-t13-5m.steps` through
`/data/bare-tmp/inv/run.sh`. One run per probe; the runs were strictly serial.

## Runs

| Run | Setting | Idle end PSS (MiB) | Peak PSS (MiB) | Steps |
| --- | --- | --- | --- | --- |
| `harden-1`, `harden-2` | `perf/breakthrough-harden`, default flags | 639, 597 | 1,306, 1,335 | 21/21, 21/21 |
| `p450-glibc` | probe, `BARE_IDLE_LOG=1 BARE_COLD_TRACE` | 1,191 | 1,330 | 21/21 |
| `p450-je` | probe, jemalloc `prof:true lg_prof_sample:14` | 659 | 1,381 | 21/21 |
| `p450-any` | probe, idle collection on any tick, `BARE_EVAC_QUIET_MS=0` | 857 | 1,033 | 21/21 |

## Why the idle collection fires late (or never)

- `Page::tick` calls `Browser::idle_collect` only when the tick ran no task and no work is due now (`crates/bare/src/page.rs`, the `!ran && !now` filter). The headless driver sleeps until the next task, so it wakes only for a task.
- In step 8 Teams runs 13 to 40 timer tasks each second. In `p450-glibc` every tick of step 8 ran a task: the log shows `tick:ran` in 306 seconds and `tick:idle_ok` in none of step 8. The idle collection did not run at all, and the idle end was 1,191 MiB.
- In the other runs the collection ran 250 to 285 s into the 300 s step, when a tick happened to run nothing. The trigger is chance.
- The 250 ms quiet gate (`evac_quiet`) blocks the same ticks: a task ran in each of them.
- An ordinary collection closes the hotness window (`start_mark`). On the main heap, collections came every 80 ms at t8+30 s. `p450-any` opened 760 windows; on the main heap none was kept, so that heap did not spill.

## Where the cold blocks go back

`p450-any` ran the idle collection at t8+32 s. One large heap spilled 1,934 blocks after a full 2.5 s window. 1,927 blocks (120 MiB) came back: 1,777 in the first 10 s, then fewer than 60 each 5 s, and none after t8+170 s.

- Faulting code: `Vm::exec` (JS) at least 1,214 (sum of its top sites), `Realm::hs_walk` (property reads through host objects) 148, `inspect_collection` (from `structuredClone`, `api_clone.rs`) 77, `Shapes::add_miss` and `dict_add` 109.
- JS functions: one small arrow function (`span=605370-605400`) 317 times; `getNode`, `cancelNotifyTimeout` and others 40 to 80 each.
- So the restores are one burst of JS work right after the collection, not a periodic timer. The 2.5 s window did not predict it. Hypothesis: the long pause of the collection looks like a time jump to Teams, and it runs a resync job.
- Restore time in this run: 1,811 ms in total. The probe frame walk adds cost; the s5 runs gave about 30 us per restore.

## What the malloc memory holds (jemalloc, `p450-je`, dump at t8+290 s, after the idle collection at t8+266 s)

Live bytes: 314.7 MiB. Bucket of the innermost matching frame:

| Bucket | MiB |
| --- | --- |
| Vex `Codes` / `Code` records | 73.7 |
| Vex shapes | 73.6 |
| Vex other | 38.8 |
| Vex `gc::summarize` (cold summaries) | 28.1 |
| `browser_idb` | 22.8 |
| CSS and style | 21.0 |
| Vex parse and compile | 17.2 |
| Images (decoded) | 13.5 |
| Vex `compile::Level` | 8.5 |
| `bare_net` and TLS | 6.0 |
| DOM | 5.4 |
| Other | 6.1 |

Top leaf frames: `Shapes::push` 36.6, `Codes::push_all` 28.1, `gc::summarize` 27.8, `Lazy::compile` 23.3, `Fc::enter` 16.6, `IdbStore::set_row` 15.6, `Shapes::shrink` 14.4, `bare_image::decode` 13.5, `Shapes::make_table` 10.2, `Lazy::wait` 10.1, `grow_fbs` 8.9.

Fragmentation estimate: glibc arenas of s5 (387.1 MiB) minus jemalloc live (314.7 MiB) = 72.4 MiB. Two runs and two allocators: this is an estimate.

## Cut list for a target under 450 MiB (ranked)

The s5 idle end (about 600 MiB) depends on a late collection. One run with an early collection ended at 857 MiB. Cut 1 makes the gain hold for the whole idle period.

1. Make the idle collection and its spill hold. Run the idle collection at the first tick after the 30 s gate, also after a task. Keep the hotness window open across ordinary collections. Spill a block only when it stayed cold in two windows that are 30 s or more apart, or after the burst that follows the first spill. Ceiling: the 120 MiB that came back, and the main heap that did not spill (about 140 MiB in s5).
2. Flush the code of functions that did not run for a long time, and compile it again from source on the next call. Ceiling: 73.7 MiB of code records plus 17.2 MiB of compile data. The part that is unused is not measured.
3. Compact the shape tables at the idle collection: drop transition tables and caches of shapes without live objects, and shrink the vectors. Ceiling: 73.6 MiB. The part that is free is not measured.
4. Allocator fragmentation: about 72 MiB (estimate). Test a cap on glibc arenas (`M_ARENA_MAX`) first; it needs no code.
5. Smaller cold summaries, or summaries in the spill file: 28.1 MiB.

Next measurements: the share of code records of functions not run since load, and the share of shapes without live objects, both at idle end.
