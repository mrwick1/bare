# Idle re-compaction and evacuation cutoff 75%

Branch: `perf/idle-compact-75`. Machine: archMachine. Plan: `docs/internal/goal-750.md` (rounds 3 and 4). Step 1 of 4 of the release plan of the 750 MiB goal.

## Change

- An idle re-compaction runs at 1.2 x live and 16 MiB slack, after a 20 s cooldown, with no cap on passes (was 1.5, 32 MiB, 60 s, 3 passes).
- An evacuation moves the cells of blocks under 75% full (was 50%).
- `BARE_EVAC_CUT` sets the cutoff (1 to 100) without a new build. `BARE_FRAG_RATIO`, `BARE_FRAG_SLACK_MIB` and `BARE_FRAG_COOLDOWN_S` already set the re-compaction.
- New tests: `crates/vex/src/heap_evac_cutoff_tests.rs`.

## Teams

`teams-t13-5m.steps`, 3 serial runs, quiet gate (load1 < 3 for 60 s, no rustc), jemalloc 5.4.0 through `LD_PRELOAD`. Idle end = mean PSS over t8+270..300 s.

| Run | Idle end MiB | Peak MiB | Load s | Steps |
| --- | ---: | ---: | ---: | --- |
| 1 | 786 | 1,157 | 36.2 | 21/21 |
| 2 | 780 | 1,127 | 36.8 | 21/21 |
| 3 | 776 | 1,157 | 33.8 | 21/21 |

Median idle end 780 MiB. Before this change (round 3 of the goal ledger) the median was 860 MiB.

## Gates

| Gate | Result |
| --- | --- |
| `cargo test -p bare-os -p bare-vex -p bare --no-fail-fast` | `bare-os` 34 pass; `bare-vex` 1078 pass, 1 ignored; `bare` 2163 pass, 4 fail, 97 ignored. The 4 failures are known on main: `browser_focus_tests::driver_focus_uses_the_event_engine_and_checkpoints`, `browser_style_svg_tests::stroke_dash_properties_write_the_style_attribute`, `browser_style_tests::prototype_key_order`, `browser_style_tests::resource_error_stops_the_script`. |
| `tools/portable_check.sh --scan` | 26 lines, the same list as main. |
| `cargo xwin check --target x86_64-pc-windows-msvc --workspace --all-targets` | exit 0. 18 warnings, none in a changed file. |
| `cargo check --target aarch64-apple-darwin --workspace --all-targets` | exit 0 with `CC_aarch64_apple_darwin=clang`. With gcc, the `psm` build script fails (`-arch` is a clang flag). |
| `cargo +nightly miri test -p bare-vex --lib -- heap::evac_cutoff_tests::` | 2 pass, 2 ignored, no UB. Under Miri the tests keep 120 cells, which do not fill a block, so the two tests that need a block 2/3 or 4/5 full are ignored. |

## Not tested

- Cost rows and test262 (they run on main after the 4 steps).
- Real execution on Windows and macOS.
