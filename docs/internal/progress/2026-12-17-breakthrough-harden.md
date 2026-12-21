# Release gates of the memory stack

Follow-up of pull request #1295 (merge commit `b022fcb4`). Machine: archMachine. Base for the comparisons: `bd709399` (main before #1295). Branch: `perf/breakthrough-harden`.

## Change

- `bare_os::spill::ram_backed(dir)` tells if a directory is on tmpfs or ramfs (`statfs`, Linux 64-bit; every other target answers `false`). `spill::dir()` picks the cache root, else the temp dir, and skips a RAM-backed one. If both are RAM-backed, it uses the first and prints one warning to stderr per process. `spill::open` (spill chunks, code slabs, cold spill on Unix) and the Windows `cold::os::open` call it.
- `bare_os::pages::trim_heap()` holds the `malloc_trim(0)` call. `Browser::idle_collect` called `malloc_trim` through its own `extern "C"`, and the portability scan flagged that. Behavior is the same, including `BARE_NO_TRIM=1`.
- New tests: `crates/os/src/spill_tmpfs_tests.rs` (3 tests) and `crates/bare/src/page_idle_wake_tests.rs` (1 test).

## GUI shell wake (step 4)

`shell.rs` (`tick`) and `control.rs` call `Page::tick` and then `Page::idle_wake`. They sleep until the earliest due time. `idle_wake` is `Browser::idle_due`: the 30 s idle gate, then `window_wait` (the end of the 2.5 s hotness window) after `idle_collect` opened the window. The code wakes at both. No fix was needed. `browser_idle_gc_tests::the_page_loop_wakes_for_the_idle_collection` already covered the page. The new test runs the shell loop pattern with a short gate and window: the first wake is the gate, the second is the end of the window, and it collects.

## Gates

| Gate | Command | Result |
| --- | --- | --- |
| tmpfs tests | `cargo test -p bare-os spill_tmpfs` | pass, 3 tests |
| idle wake | `cargo test -p bare --lib idle` | pass, 33 tests (incl. the new one) |
| Portability scan | `tools/portable_check.sh --scan` | fails the same way on `bd709399` (26 lines, `downloads/run.rs`, `force.rs`, `browser_idb_log.rs`, `mcp/*`, `net/disk_cache.rs`, ...). The one hit from the stack (`malloc_trim` in `browser.rs`) is fixed. The list is now the same as on base. |
| Windows | `cargo xwin check --target x86_64-pc-windows-msvc --workspace --all-targets` | exit 0. One new warning: `SpillSlab.backend` is never read (`slab.rs:165`). |
| macOS | `cargo check --target aarch64-apple-darwin --workspace --all-targets` | exit 0 |
| Tests | `cargo test -p bare-os -p bare-vex -p bare --no-fail-fast` | `bare-os` 34 pass; `bare-vex` 1073 pass, 1 ignored; `bare` 2138 pass, 5 fail, 97 ignored. The 5 failures are the expected ones: `browser_focus_tests::driver_focus_uses_the_event_engine_and_checkpoints`, `browser_intersection_tests::chrome_cases`, `browser_style_svg_tests::stroke_dash_properties_write_the_style_attribute`, `browser_style_tests::prototype_key_order`, `browser_style_tests::resource_error_stops_the_script`. |
| test262 | `tools/js/test262_js2.sh -o <dir>` with `TEST262_RUN` per tree | base: 31,409 pass, 429 fail, 8,028 skip. New: 31,409 pass, 429 fail, 8,028 skip. No test changed. Checkout `e4fbf577`. |

## Miri

Nightly `miri 0.1.0 (59cbdee2e7 2026-11-17)`.

| Command | Result |
| --- | --- |
| `cargo +nightly miri test -p bare-os --lib -- slab::` | 7 pass, no UB (3,881 s). Miri uses the heap backend, not the file backend. |
| `cargo +nightly miri test -p bare-os --lib -- spill::` | 0 tests run. The spill tests and the tmpfs tests are `cfg(not(miri))`. |
| `cargo +nightly miri test -p bare-os --lib -- cold::` | 0 tests run. The cold module has `cfg(not(miri))` tests and no OS code under Miri. |
| `cargo +nightly miri test -p bare-vex --lib -- heap::cold_inplace_tests:: heap::cold_seg_tests:: heap::evac_seg_tests::` | 0 run, 10 ignored (`cfg_attr(miri, ignore)`). The module names are `heap::…`, not `heap_…`. |

Miri checked no mmap, file, signal or `mprotect` code of the stack. Those paths have only the native tests.

## Cost rows

`tools/js/cost_matrix.sh -o /data/bare-tmp/cost-harden.raw /data/bare-tmp/t-costbase /data/bare-tmp/t-harden`. Base `bd709399` (release build), new = this branch. 394 rows, 3 runs per row (minimum), instruction counts. Mean change: glibc +0.162%, jemalloc +0.603% (60 rows measured under jemalloc). 25 rows are over +0.5% under both allocators. 35 more are over under one allocator only (mostly small `bare-stress` rows). The `codegen-units=1` check did not run.

| Row | glibc | jemalloc |
| --- | ---: | ---: |
| `bare-stress run grid-dense 5000` | +3.438% | +3.258% |
| `bare-stress run grid-dense 50000` | +3.491% | +3.462% |
| `examples/loader_load modules 10` | +1.071% | +0.863% |
| `examples/observer_load raf 1` | +0.623% | +0.608% |
| `examples/observer_load raf 10` | +0.767% | +0.638% |
| `examples/platform_load query 10` | +0.554% | +0.591% |
| `examples/preload_load dups 1` | +1.293% | +0.664% |
| `examples/preload_load font 1` | +1.270% | +0.716% |
| `examples/preload_load script 1` | +1.340% | +1.387% |
| `examples/preload_load style 1` | +1.192% | +0.632% |
| `examples/scheduler_load messages 1` | +0.709% | +0.651% |
| `examples/scheduler_load messages 10` | +0.585% | +0.562% |
| `examples/scheduler_load mixed 1` | +1.084% | +0.955% |
| `examples/scheduler_load mixed 10` | +1.094% | +1.098% |
| `examples/scheduler_load timers 10` | +0.668% | +0.603% |
| `examples/scroll_load 1000 300` | +0.628% | +0.627% |
| `examples/sheets_load dynamic 10` | +0.583% | +0.526% |
| `examples/streams_load churn 1` | +0.811% | +0.615% |
| `examples/streams_load churn 10` | +0.772% | +0.678% |
| `examples/streams_load flow 1` | +0.859% | +0.818% |
| `examples/streams_load flow 10` | +0.936% | +0.930% |
| `examples/streams_load many 1` | +0.753% | +0.640% |
| `examples/streams_load many 10` | +0.692% | +0.631% |
| `examples/streams_load pending 1` | +1.051% | +0.938% |
| `examples/streams_load pending 10` | +1.071% | +1.052% |

- `grid-dense 5000` and `50000` have the same numbers in `2026-12-16-malayalam-shaping.md` (pull request #1294, which is also between `bd709399` and `b022fcb4`). That change causes them, not the stack.
- The small rows (about 2 to 5 million instructions) grow by a fixed 30,000 instructions under both allocators (for example `block-deep 40`: +30,643). The cause is not known. The other 23 rows are not attributed to a pull request: `bd709399..b022fcb4` holds the stack, #1293 and #1294. Hypothesis: start-up or per-realm cost.
- `examples/console_load retain 1` and `retain 10` fail to run on both trees (`internal error: entered unreachable code`). This is not new.
- This change did not edit `cost-debt.md` (repo rule). The owner session copies the rows.

## Not tested

- Teams runs and wall times (the orchestrator runs them).
- Spill files on a real tmpfs `/tmp` through the whole browser. The unit tests check `ram_backed` and `pick` only. The one-time stderr warning was not seen in a run.
- The cost rows at `codegen-units=1`.
- Real execution on Windows and macOS. The checks only compile.
- The file backend, mmap and signal paths under Miri.
- Attribution of the cost rows between #1293, #1294 and the stack.
