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

- Fault-backs after the cold spill. They are counted at the next collection, and no idle collection ran after the spill in the journey.
- The cost rows (`cost_matrix.sh -g`) and test262 counts.
- jemalloc builds, Windows and macOS.
- Spill files on tmpfs: the slab and spill chunks use the cache directory. With a fallback to the temp directory on tmpfs, a release saves no RAM (hypothesis).
- Why `BARE_COLD_SEG=1` doubles the pinned blocks (hypothesis: `PIN_COLD` holds the targets of spilled cells).
