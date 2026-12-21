# Value-string cache for JSON.parse and the structured clone

Branch: `perf/value-str-cache`. Machine: archMachine. Plan: `docs/internal/goal-750.md` (round 5). Step 3 of 4 of the release plan of the 750 MiB goal.

## Change

- `Realm::value_str` makes the strings that `JSON.parse` and the structured clone read. Equal strings up to 8,192 units share one cell: a direct-mapped cache of 4,096 slots per realm, keyed by the hash. A hit compares the hash and every unit.
- The cache is emptied when the heap marks or moves cells (`Heap::moves`, which `start_mark` and `evacuate` count). A collection stops the world, so no cell in the cache is freed or moved while the cache holds it.
- Strings are immutable cells, so sharing one is not observable in JavaScript.
- `BARE_STR_CACHE=0` turns the cache off without a new build.
- New tests: `crates/vex/src/bi_json_value_cache_tests.rs`, `crates/vex/src/bi_json_value_cache_gc_tests.rs`, `crates/vex/src/api_clone_value_cache_tests.rs`. The GC tests parse and clone one-byte, two-byte, surrogate and 8,192-unit strings between collections that move cells. Debug builds poison emptied blocks. With the cache never emptied, the JSON test fails on a poisoned cell. The clone test does not fail then: a stale cell reads poison, so the hash check misses and a new cell is made.

## Teams

`teams-t13-5m.steps`, 3 serial runs, quiet gate, jemalloc through `LD_PRELOAD`. Base: step 2 (#1321), median 757 MiB, load 39.5 s (5 runs).

| Run | Idle end MiB | Peak MiB | Load s | Steps |
| --- | ---: | ---: | ---: | --- |
| 1 | 715 | 969 | 38.0 | 21/21 |
| 2 | 706 | 1,080 | 34.1 | 21/21 |
| 3 | 702 | 1,017 | 35.9 | 21/21 |

Median idle end 706 MiB (-51). Peak 969 to 1,080 MiB (step 2: 1,088 to 1,123). Median load 35.9 s. The goal runs of round 5 gave -24 for this change on an older base; the cause of the larger gain here is not known.

## Gates

| Gate | Result |
| --- | --- |
| `cargo test -p bare-os -p bare-vex -p bare --no-fail-fast` | `bare-os` 34 pass; `bare-vex` 1096 pass, 1 ignored; `bare` 2163 pass, 4 fail (the 4 that main has), 97 ignored. |
| test262 (checkout `e4fbf577`) | main: 31,409 pass, 429 fail, 8,028 skip. This branch: the same. |
| `cargo +nightly miri test -p bare-vex --lib -- bi_json::value_cache` | 6 pass, no UB (346 s). |
| `tools/portable_check.sh --scan` | 26 lines, the same list as main. |
| `cargo xwin check` (Windows) | exit 0, 18 warnings, none in a changed file. |
| `cargo check --target aarch64-apple-darwin` | exit 0 (`CC_aarch64_apple_darwin=clang`). |

## Cost rows

`tools/js/cost_matrix.sh` against main (merge of #1321), 394 rows. Mean change: glibc -0.001%. No row is over +0.5%. `examples/console_load retain 1` and `retain 10` fail to run on both trees (known).

## Not tested

- The clone stress test under Miri.
- Real execution on Windows and macOS.
