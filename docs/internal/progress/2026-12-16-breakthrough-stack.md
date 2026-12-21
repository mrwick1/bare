# Breakthrough stack: idle caches, code slab, hot/cold evacuation (2026-12-16)

Branch `perf/breakthrough-stack`, off `perf/teams-memory-fixes` (`a18ff5ce`). Three tracks merged in order, with a Teams run after each merge.

## What changed

- Stage 1, `perf/idle-caches-trim`: the idle collection drops the feedback vectors and shrinks their tables (`Realm::drop_feedback`, called in `Realm::raw_collect` when the collection may move cells). Script texts from 256 B to 64 KiB go into shared spill chunks (`spill::pack`, `Src::Packed`). `Browser::idle_collect` calls `malloc_trim(0)` on Linux glibc. `BARE_NO_TRIM=1` turns the trim off.
- Stage 2, `perf/spill-code-slab`: `bare_os::slab::SpillSlab` keeps write-once arrays in file-backed chunks of 4 MiB. The arrays are script facts (`facts::Frozen`), finished code arrays (`bytecode::Tab`), sealed root maps and data literals. `Browser::idle_collect` calls `bare_vex::bytecode::release_slabs()` before the trim.
- Stage 3, `perf/segregated-cold-evac`: `BARE_EVAC_SEG=1` or `BARE_COLD_SEG=1` opens a hotness window (2.5 s, `BARE_EVAC_WINDOW_MS`) before the idle collection. The window protects block pages and records the first touch. The idle evacuation then packs hot and cold cells into separate blocks, with a fill cutoff of 85%. `BARE_COLD_SEG=1` spills only the cold blocks, after the evacuation. The host waits for the window (`Eng::evac_window`, `Browser::window_wait`). With no flag, nothing changes.
- Not done: removal of `PIN_HOST_TRACE`. 37 host modules keep raw value copies with no slot to rewrite. The owner chose to keep the pin.

## Measurements

Machine: archMachine, 16 cores, idle except the run. Binary: `--profile profiling` `bare-drive`. Journey: `/data/bare-tmp/inv/run.sh` with `teams-t13-5m.steps`, `BARE_EVAC_LOG=1`. Runs were strictly serial, with no build in the background. Idle end PSS is the mean of the last 30 samples of step 8. Two runs per stage.

| Stage                               | Runs idle end PSS (MiB) | Mean idle end | Runs peak PSS (MiB) | Mean peak | Delta idle vs ref | Steps        |
| ----------------------------------- | ----------------------- | ------------- | ------------------- | --------- | ----------------- | ------------ |
| Reference `caf5da8f`                | -                       | 1,031         | -                   | 1,342     | 0                 | 21/21        |
| 1: idle caches + trim               | 922, 915                | 918.5         | 1,327, 1,324        | 1,325.5   | -112.5            | 21/21, 21/21 |
| 2: + code slab                      | 826, 824                | 825           | 1,320, 1,318        | 1,319     | -206              | 21/21, 21/21 |
| 3: + segregated evac, default flags | 820, 817                | 818.5         | 1,321, 1,309        | 1,315     | -212.5            | 21/21, 21/21 |
| 3: `BARE_COLD_SEG=1`                | 705, 706                | 705.5         | 1,326, 1,324        | 1,325     | -325.5            | 21/21, 21/21 |

Time from start to step 8 (ok): 40 to 49 s for all stages. The reference runs `def1`, `def2` took 42 s and 39 s.

`BARE_COLD_SEG=1`, idle collection, two large heaps per run (from `evacseg:` and `coldseg:`):

| Run | Hot MiB   | Cold MiB packed | Cold blocks spilled | Watch faults  |
| --- | --------- | --------------- | ------------------- | ------------- |
| 1   | 4.6 + 3.9 | 61.2 + 55.4     | 1,002 + 922         | 1,020 + 1,139 |
| 2   | 3.9 + 3.9 | 57.2 + 56.1     | 950 + 918           | 723 + 730     |

No block was refused. Pinned blocks at the idle evacuation: about 430 to 540 per large heap with default flags, and 668 to 1,189 with `BARE_COLD_SEG=1`. The log does not split pins by source, so the count of `PIN_HOST_TRACE` pins is not known.

## Tests

`cargo test -p bare-os -p bare-vex -p bare --no-fail-fast` after each stage. At stage 3: `bare-os` 31, `bare-vex` 1071 (1 ignored), `bare` 2137 passed. The same 5 tests fail as on the base: `browser_focus_tests::driver_focus_uses_the_event_engine_and_checkpoints`, `browser_intersection_tests::chrome_cases`, `browser_style_svg_tests::stroke_dash_properties_write_the_style_attribute`, `browser_style_tests::prototype_key_order`, `browser_style_tests::resource_error_stops_the_script`.

## Not tested

- The cost rows (`cost_matrix.sh -g`) and test262 counts.
- jemalloc builds, Windows and macOS.
- Spill files on tmpfs: the slab and spill chunks use the cache directory. With a fallback to the temp directory on tmpfs, a release saves no RAM (hypothesis).
- Miri on the new in-place spill pass and on `cold::restore_nanos`.
- A spill of large cells. They are not watched and stay in RAM: 9.5 to 18.8 MiB per large heap.

## Stage 4: in-place spill of untouched blocks, cold spill on by default (2026-12-17)

### Why the pinned blocks grew with `BARE_COLD_SEG=1`

The `evacsrc:` log splits the pinned bytes by source. `PIN_COLD` is 0 KiB in both modes. The growth comes from the fill cutoff: 85% instead of 50% makes more blocks candidates for the evacuation (sparse blocks 3,149 to 4,242 and 2,281 to 3,814 per large heap). More candidates hold a pinned cell. `PIN_HOST_TRACE` holds 23.4 + 10.1 MiB with default flags and 41.8 + 28.1 MiB with `BARE_COLD_SEG=1`.

### What changed

- `Heap::spill_cold_dest` spills more blocks after the cold destination blocks. A block of a normal size class spills in place when it has live cells and no page after page 0 was touched in the hotness window. The pass skips blocks that hold atoms or symbols (`holds_fixed`) and blocks that `gc::summarize` refuses. Page 0 keeps the block header and stays in RAM.
- `BARE_COLD_SEG` is on by default. `BARE_COLD_SEG=0` turns it off. Since 2026-12-18 it is off by default, and `BARE_COLD_SEG=1` turns it on. Each realm has its own switch (`Realm::cold_seg`) and window length (`Realm::evac_window`) for tests.
- `BARE_EVAC_LOG=1` logs the in-place counts (`coldseg:`), the fault-backs after each collection (`coldback:`) and the heap bytes every 20 s (`vexmem:`). `bare_os::cold::restore_nanos` gives the time spent in restores.
- Tests: `heap_cold_inplace_tests.rs`. A pinned block and a dense block that the window did not touch spill in place. A raw read through the old address brings each block back with the same values. A block touched in the window stays in RAM.

### Measurements

Same machine, journey and method as above. `s4`: in-place spill with `BARE_COLD_SEG=1`, before the merge of main. `s5`: the same code after the merge of `origin/main` (`b9984d65`), with default flags. Load time is the sum of steps 2 to 7. The chat switch time is the sum of the three switch pairs (steps 12+13, 16+17, 19+20).

| Build                       | Idle end PSS (MiB) | Mean idle end | Peak PSS (MiB) | Load (s)   | Chat switches (s) | Steps        |
| --------------------------- | ------------------ | ------------- | -------------- | ---------- | ----------------- | ------------ |
| Stage 3, `BARE_COLD_SEG=1`  | 705, 706           | 705.5         | 1,326, 1,324   | 37.2, 34.1 | 12.1, 11.2        | 21/21, 21/21 |
| s4, `BARE_COLD_SEG=1`       | 642, 696           | 669           | 1,347, 1,347   | 43.1, 42.6 | 10.7, 9.3         | 21/21, 21/21 |
| s5, main merged, no flags   | 556, 641           | 598.5         | 1,323, 1,319   | 40.6, 39.7 | 10.0, 11.6        | 21/21, 21/21 |

The idle collection runs late in step 8 (about 250 to 285 s into the 300 s step). The last 30 samples of step 8 cover the spill and the first fault-backs. Teams activity at that time moves the idle end value by up to 90 MiB between runs.

Spill per large heap at the idle collection (s5):

| Run | Evacuated cold MiB | In place MiB | In place blocks (dense + other) | Refused in place | Large cells in RAM (MiB) |
| --- | ------------------ | ------------ | ------------------------------- | ---------------- | ------------------------ |
| 1   | 60.5 + 50.5        | 85.4 + 80.4  | 902+943, 1,037+838              | 234, 10          | 18.8 + 9.6               |
| 2   | 59.6 + 54.2        | 78.3 + 76.6  | 842+838, 1,005+667              | 161, 8           | 18.7 + 9.5               |

Blocks spilled in total: 5,604 and 5,284. Restores after the spill (all heaps, from `bare_os::cold`):

| Run | Idle, rest of step 8 | Chat switches, steps 9 to 21 |
| --- | -------------------- | ---------------------------- |
| s5 1 | 1,898 (61.5 ms)     | 2,696 (69.6 ms)              |
| s5 2 | 2,107 (60.5 ms)     | 2,183 (59.1 ms)              |

A restore costs about 30 us. The restores add less than 0.1 s to the chat switches.

Idle end smaps of s5 run 2 (snapshot at 662 MiB PSS; mappings sorted by kind, 647 MiB total):

| Kind                                   | PSS (MiB) |
| -------------------------------------- | --------- |
| glibc thread arenas                    | 363.5     |
| Vex blocks (64 KiB aligned anon)       | 215.1     |
| glibc main arena                       | 23.6      |
| Other anon                             | 17.4      |
| Binary                                 | 16.8      |
| Spill and slab files                   | 10.1      |

The glibc thread arenas are now the largest item. Hypothesis: they hold the host DOM, style, layout and Rust collections of the worker threads.

### Tests

`cargo test -p bare-os -p bare-vex -p bare --no-fail-fast` on `b9984d65`: `bare-os` 31, `bare-vex` 1073 (1 ignored), `bare` 2137 passed. The same 5 base tests fail as above.
