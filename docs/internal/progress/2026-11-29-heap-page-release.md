# Heap page release (E2), 2026-11-29

Design: `../design-heap-fragmentation.md`, option E2. Measurements that chose it: `2026-11-29-ladybird-ideas-measure.md`.

## What changed

- `bare_os::pages`: `PAGE`, `release` and `reuse`. Linux uses `madvise(MADV_DONTNEED)`. macOS uses `MADV_FREE_REUSABLE` and `MADV_FREE_REUSE`. Windows uses `VirtualFree(MEM_DECOMMIT)` and `VirtualAlloc(MEM_COMMIT)`. Under Miri, `release` fills the bytes with `0xa5`.
- `heap.rs`: each block header has a 16-bit mask of released pages. `Heap::release_free_pages` gives back each page that no marked cell touches. The sweep and `visit_dead` skip the cells of released pages. When a class has no free cell, the allocator takes back one released page before it maps a new block, and links the cells that the page completes. A pooled block with released pages is committed again before it is used.
- `interp_rt.rs`: `Realm::collect` calls `release_free_pages` after each collection. `BARE_HEAP_RELEASE=0` turns it off.

## Release between tasks only: not enough

The design proposed a release at collections between tasks only (`raw_collect`). The first build did that. Result on the same A/B as below (46 journeys, 3 runs): idle PSS -9.7 of 1,997.3 MiB, peak PSS -21.1 of 2,049.5 MiB. That is at the noise level.

Cause (verified with a temporary counter): most journeys never collect between tasks. MDN collects once between tasks (2.6 MiB released). crates.io, GitHub Docs, Substack and craigslist collect zero times between tasks. All their collections run inside a task. So the release now runs after each collection.

## Measurements

- Machine: archMachine (16 threads), shared with other sessions. Memory and process CPU time only.
- Binary: `bare-drive` release build of this branch. Arm "off" sets `BARE_HEAP_RELEASE=0`. Arm "on" leaves it unset. The arms alternate in order per run.
- Inputs: the 48 public journeys of `tools/drive/public`, live sites, each with a 20 s idle tail. curl-se and duckduckgo failed on all runs in both arms and are not counted (they also failed on main in the earlier measurement).
- Runs: 3 per arm. PSS of the process every 100 ms. Peak: the largest sample. Idle: the mean of the samples of the last 10 s. The table gives the sum over the journeys of the median of each journey.

| Item                  | Off (MiB) | On (MiB) | Change (MiB) |
| --------------------- | --------: | -------: | -----------: |
| Idle PSS, 46 journeys |   2,077.1 |  2,010.8 |        -66.2 |
| Peak PSS, 46 journeys |   2,100.9 |  2,068.0 |        -32.9 |
| Idle PSS, 38 steady   |   1,154.1 |  1,127.9 |        -26.2 |
| Process CPU (ms)      |    23,408 |   22,885 |       -2.2 % |

- "Steady": the 8 journeys whose runs spread by more than 5 MiB in one arm are left out (for example go.dev: 94.3, 96.2, 96.8 off and 118.1, 84.4, 30.9 on). The steady figure, -2.3 %, is the safer estimate.
- 40 journeys use less idle memory and 2 use more (by more than 0.2 MiB).
- Largest gains among the steady journeys: MDN -4.0, Wikipedia article -3.7, w3c -2.7, Wiktionary portal, Wikipedia search and Wikipedia portal -1.7 each. Largest losses: nodejs.org +1.5, python-docs-search +1.0 MiB.
- The 8 noisy journeys: craigslist, devto, GitHub Docs, go.dev, Next.js docs, python-docs-search-results, python.org docs link, Substack. Their medians also fell (by 40.0 MiB together), but their spread is too large to trust that number.
- The CPU change is within the noise of live sites. The release adds no measured CPU cost.
- The design estimated up to 47.3 MiB of free pages at the heap peak. The PSS gain is smaller because a released page comes back when the class needs cells again, and because the estimate counted pages at every collection, not at the idle end.

## Cost rows

`interp_load`, `perf stat -e instructions:u`, minimum of 3 runs, base `9fcd7beb` (only docs changed on main since then).

| Row               |     glibc |  jemalloc |
| ----------------- | --------: | --------: |
| `loopfn 1000000`  | +0.0008 % | +0.0009 % |
| `calls 1000000`   | +0.0002 % | +0.0003 % |
| `fib 30`          | +0.0001 % | +0.0002 % |
| `closures 200000` | +0.1814 % | +0.1798 % |
| `objects 200000`  | +0.3142 % | +0.3066 % |

All rows are within +0.5 %. `closures` and `objects` collect, and each collection now reads the mark bits of the sparse blocks. The system calls run in the kernel and are not in `instructions:u`.

## Tests

- New: `heap_release_tests.rs` (5 tests): only pages with no live cell go back and live cells keep their bytes; the sweep links no cell of a released page; released pages are taken back before a new block, and each cell is given once; the dead cell walk skips released pages; a pooled block with released pages works for another class. With the skip in the sweep removed, 2 tests fail. With the skip in `visit_dead` removed, 1 test fails.
- `bare_os::pages`: `a_released_page_can_be_used_again`.
- `cargo test -p bare-vex --lib -- interp gc:: api heap`: 139 passed. `t`: passed.
- Miri: `cargo +nightly miri test -p bare-vex --lib -- heap::`: 20 passed.

## Not tested

- Windows and macOS: the release and reuse calls were not run there.
- Teams and WhatsApp (owner hold, 2026-11-29): long-lived pages are where the gain should be largest.
- Page faults when released pages are used again: not counted.
- Linux with pages larger than 4 KiB: `madvise` fails on a 4 KiB range there, and the page stays in use (no gain, no error).
- Evacuation (E1): not decided. After this change, measure the evacuable bytes again before a design review.
