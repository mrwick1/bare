# jemalloc in the Linux binaries

Branch: `perf/jemalloc-linux`. Machine: archMachine. Plan: `docs/internal/goal-750.md`. Step 4 of 4 of the release plan of the 750 MiB goal.

## Change

- `bare-drive` and `bare-mcp` have a default feature `jemalloc`. On Linux it links `tikv-jemallocator` 0.8 (jemalloc 5.4.0) as the global allocator. Windows and macOS keep the system allocator. `--no-default-features` builds without it.
- The allocator has prefixed symbols (`_rjem_`): it serves Rust allocations. C code (libc, system libraries) still uses glibc malloc, so `bare_os::pages::trim_heap()` keeps its `malloc_trim(0)` for that part. jemalloc reads its options from `_RJEM_MALLOC_CONF`, not `MALLOC_CONF`.

## Teams

`teams-t13-5m.steps`, 5 serial runs, quiet gate, no `LD_PRELOAD`. The smaps of each run maps no `libjemalloc.so`. Base: step 3 (#1322) with jemalloc 5.4.0 through `LD_PRELOAD`: median 706 MiB, load 35.9 s (3 runs).

| Run | Idle end MiB | Peak MiB | Load s | Steps |
| --- | ---: | ---: | ---: | --- |
| 1 | 704 | 986 | 34.9 | 21/21 |
| 2 | 728 | 993 | 38.6 | 21/21 |
| 3 | 710 | 1,002 | 35.6 | 21/21 |
| 4 | 699 | 998 | 36.4 | 21/21 |
| 5 | 699 | 1,004 | 37.0 | 21/21 |

Median idle end 704 MiB: the goal (750 MiB) holds without `LD_PRELOAD`. Peak 986 to 1,004 MiB. Median load 36.4 s. The prefixed allocator gave the same idle end as the preloaded one; the C allocations that stay on glibc did not add a measurable amount.

## Gates

| Gate | Result |
| --- | --- |
| `nm bare-drive` | 593 `_rjem_` symbols; `ldd` lists no jemalloc library. |
| `cargo check -p bare-drive -p bare-mcp --no-default-features` | exit 0. |
| `cargo test -p bare-os -p bare-vex -p bare --no-fail-fast` | only the 4 failures that main has. |
| `cargo xwin check` (Windows) | exit 0, 18 warnings, none in a changed file. The feature has no dependency there. |
| `cargo check --target aarch64-apple-darwin` | exit 0 (`CC_aarch64_apple_darwin=clang`). |
| `tools/portable_check.sh --scan` | 26 lines, the same list as main. |

## Not tested

- The arm64 Linux build on this machine: the target is not installed. The release container builds it (`tools/release-local.sh`).
- A musl build.
- Real execution on Windows and macOS (no allocator change there).
