# jemalloc options of the Linux binaries

Branch: `perf/jemalloc-conf`. Machine: archMachine. Follow-up of #1324 (jemalloc in `bare-drive` and `bare-mcp`).

## Problem

With the jemalloc defaults (64 arenas on this machine, thread cache up to 32 KiB), a short page load peaked higher than with glibc malloc. Peak RSS of 6 public journeys (`tools/journeys/triage.sh`, release `bare-drive` of main, 2 rounds each, KiB / 1024):

| Journey | glibc | jemalloc defaults | `narenas:2,tcache_max:1024` |
| --- | ---: | ---: | ---: |
| devto-home | 45-48 | 53 | 47-49 |
| github-docs-home | 59 | 85-88 | 65-76 |
| mdn-reference | 40-41 | 53 | 44 |
| nextjs-docs | 99-117 | 131-139 | 103-123 |
| react-docs | 45-54 | 53-64 | 45-48 |
| substack-home | 104 | 128-131 | 111-112 |

Other options measured on the same rows: `narenas:1` (github 72-73, substack 127-129), `dirty_decay_ms:1000,muzzy_decay_ms:0` (substack 126-128), `background_thread:true,dirty_decay_ms:1000,muzzy_decay_ms:0,narenas:2` (substack 116-120).

## Change

`bare-drive` and `bare-mcp` export `_rjem_malloc_conf` = `narenas:2,tcache_max:1024`. `_RJEM_MALLOC_CONF` overrides it. With `_RJEM_MALLOC_CONF=stats_print:true`, both binaries print `opt.narenas: 2` and `opt.tcache_max: 1024` (main: 64 and 32768).

## Teams

`teams-t13-5m.steps`, 5 serial runs, quiet gate, no `LD_PRELOAD`, main binary with `_RJEM_MALLOC_CONF=narenas:2,tcache_max:1024` (the same options as this change). Base: main with the defaults (#1324): median 704 MiB, peak 986-1,004 MiB, load 36.4 s.

| Run | Idle end MiB | Peak MiB | Load s | Steps |
| --- | ---: | ---: | ---: | --- |
| 1 | 675 | 988 | 37.9 | 21/21 |
| 2 | 680 | 982 | 39.2 | 21/21 |
| 3 | 681 | 992 | 36.0 | 21/21 |
| 4 | 673 | 978 | 36.0 | 21/21 |
| 5 | 644 | 948 | 34.5 | 21/21 |

Median idle end 675 MiB (-29). Peak 948 to 992 MiB. Median load 36.0 s.

## Gates

| Gate | Result |
| --- | --- |
| `stats_print` of `bare-drive` (profiling, release) and `bare-mcp` (release) | `opt.narenas: 2`, `opt.tcache_max: 1024`. |
| `cargo xwin check -p bare-drive -p bare-mcp` (Windows) | exit 0. |
| `cargo check --target aarch64-apple-darwin -p bare-drive -p bare-mcp` | exit 0. |

## Not tested

- Teams with the built-in options. The runs above set the same options through the environment; `stats_print` shows the same values.
- Contention on many threads: 2 arenas serve all threads. Load time on Teams did not change.
- arm64 Linux (the release container builds it).
