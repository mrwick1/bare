# Packed scope levels and lazy waits

Branch: `perf/packed-scopes`. Machine: archMachine. Plan: `docs/internal/goal-750.md` (round 5). Step 2 of 4 of the release plan of the 750 MiB goal.

## Change

- A shared scope level (`compile::Level`) keeps its captured names in one string and its bindings in one boxed slice (`Bindings::Packed`). A level with more than `INDEX_MIN` names is sorted by name and searched by binary search; it has no hash index. A module level with property bindings keeps the old form (`Bindings::Full`).
- The lazy-compile waits (`script::Lazy::pending`) are chunks of 256 rows with one column per field and bit sets for `self_name` and `done`.
- A code index or a unit past `u32::MAX` stops with a message (`row`); a cast would wrap.
- New tests: `crates/vex/src/compile_packed_scope_tests.rs`, `crates/vex/src/compile_packed_scope_stress_tests.rs`, `crates/vex/src/script_packed_wait_tests.rs`. The stress tests cover a direct eval in a lazy arrow over 65,000 names, the compile error past 65,535 slots, and a closure that reads 100 levels.

## Teams

`teams-t13-5m.steps`, 5 serial runs, quiet gate, jemalloc through `LD_PRELOAD`. Base: step 1 (#1318), median 780 MiB, load 36.2 s.

| Run | Idle end MiB | Peak MiB | Load s | L3 s | Steps |
| --- | ---: | ---: | ---: | ---: | --- |
| 1 | 757 | 1,088 | 48.8 | 24.0 | 21/21 |
| 2 | 794 | 1,102 | 50.1 | 26.5 | 21/21 |
| 3 | 754 | 1,123 | 37.1 | 17.0 | 21/21 |
| 4 | 760 | 1,108 | 39.5 | 17.9 | 21/21 |
| 5 | 751 | 1,118 | 38.8 | 16.6 | 21/21 |

Median idle end 757 MiB (-23). Median load 39.5 s (step 1: 36.2 s). Runs 1 and 2 were slow in step L3 (the first page load). Runs 3 to 5 were not. The earlier goal runs with this change and the string cache had load 35.6 to 38.0 s and L3 15.1 to 16.8 s. Hypothesis: network time in L3, not the compiler. The cost rows show a mean of +0.012%.

## Gates

| Gate | Result |
| --- | --- |
| `cargo test -p bare-os -p bare-vex -p bare --no-fail-fast` | `bare-os` 34 pass; `bare-vex` 1089 pass, 1 ignored; `bare` 2163 pass, 4 fail (the 4 that main has), 97 ignored. |
| test262 (`tools/js/test262_js2.sh`, checkout `e4fbf577`) | main: 31,409 pass, 429 fail, 8,028 skip. This branch: the same. No test changed. |
| `tools/portable_check.sh --scan` | 26 lines, the same list as main. |
| `cargo xwin check` (Windows) | exit 0, 18 warnings, none in a changed file. |
| `cargo check --target aarch64-apple-darwin` | exit 0 (`CC_aarch64_apple_darwin=clang`). |
| Miri | Not run: the change has no unsafe code. |

## Cost rows

`tools/js/cost_matrix.sh` against main (merge of #1318), 394 rows, release builds. Mean change: glibc +0.012%.

| Row | glibc | jemalloc |
| --- | ---: | ---: |
| `examples/loader_load modules 10` | +1.354% | +1.068% |

Over under glibc only: `examples/loader_load modules 1` (+0.544%; jemalloc -0.900%). `examples/console_load retain 1` and `retain 10` fail to run on both trees (known). Hypothesis: the module rows build many small levels, and the sort and the packed string cost more than the old `Vec` per level.

## Not tested

- The cost rows at `codegen-units=1`.
- 200 nested closures: the parser stops at its nesting limit first (`SyntaxError: nesting too deep`), with or without this change.
- Real execution on Windows and macOS.
