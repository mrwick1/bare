# Dead blocks go back at once; no collection every 32 rounds

Base: 2b0c4784. Machine: archmachine (Ryzen 9 5900HX, 16 threads, shared with other builds). Measurements: `perf stat -e instructions:u`, 3 runs per cell, release build with symbols. Page and scripts: `~/.cache/10wh/fix/gc-release/`.

## Fix 1: dead blocks go back at the end of the collection

Problem. A burst of garbage leaves its memory mapped until the next collection. Page of 100,000 live objects, a click makes 1.5 M objects and drops them (`bare-mcp`, `gar2.html`): RSS 29 MB, then 122 MB after the click, and still 122 MB after idle. The next small click went back to 32 MB.

Cause. `Heap::finish_mark` counted `live == 0` for a block but left it in `unswept`. `release_free_pages` skips such blocks. The sweep freed them at the next collection, or at the first allocation of the same size class.

Design. `finish_mark` calls `Heap::release` on each block with no marked cell and drops it from `unswept`. The pool keeps `POOL_KEEP` (4) blocks, as the sweep did. Time: one pass over the blocks that `finish_mark` already visits. This does the work of the sweep earlier, so the total number of `munmap` calls stays the same. Everything that must see dead cells runs before `finish_mark`: `visit_dead`, the weak tables, the owner prune, `Atoms::sweep` and `Shapes::finish_marks`. An armed or cold block is not in `unswept`. The sweep of a block with `live == 0` did exactly this release, including `unwatch_block`. Rejected: a timer or an idle hook in the MCP session loop (the owner said no; it adds a second path for the same work).

| Case (3 runs) | base | after |
|---|---|---|
| `bare-mcp` gar2: RSS after click | 122 MB | 29 MB |
| same, 3 s idle | 122 MB | 28 MB |
| same, after small click | 32 MB | 31 MB |
| same, VmHWM | 133 MB | 132 MB |
| `--run` churn_loop (100k live, 60 x 150k garbage): instructions | 21.570 G | 21.568-21.570 G |
| same: page faults | 219.5 k | 218.7 k |
| churn_small (300 x 20k garbage): instructions | 12.620 G | 12.617-12.620 G |
| plain page: instructions | 0.049 G | 0.049 G |
| lh_400000_1 / lh_1600000_1 | 0.931 G / 3.617 G | 0.931 G / 3.617 G |

The peak inside the click does not change (132 MB): the garbage is made before the collection. Steady churn does not map or unmap more than before: the old sweep already unmapped every empty block of a class at its first allocation. System time moves between 0.57 and 0.79 s across runs on the shared machine; the page-fault count is the reliable number and it is equal or lower.

Hunter's number of 219 MB high-water after four clicks was not reproduced here (one click, then one small click: 132 MB).

## Fix 2: no collection every 32 rounds

Problem. `browser_loader.rs` collected when `rounds % 32 == 0`, next to `collect_due()`. A page with many back-to-back rounds collected the whole heap every 32 rounds.

Cause. The clause comes from the first loader commit (4ae375db, 2026-11-05). `collect_due()` came later: it asks on heap growth (`Heap::due`), on native external bytes, on the event count and on node arena growth. The window shell (`browser_ui.rs`) uses `collect_due()` only. `rounds` starts at 0 in each live turn, so the clause never fired there.

Design. `PageLimits::collect_every` stays, default 0: a period of 0 means only `collect_due()`. The test `a_pending_dynamic_script_survives_collections` still sets 1 to force a collection in each round. Rejected: collect on growth since the last collection (the heap, the events and the arena already do this in `collect_due()`).

What the clause bounded and what covers it now:
- Script heap, wrappers, listeners (events), detached DOM trees (arena): `collect_due()`.
- Blobs, canvases, images: hypothesis: their buffers are large cells of the Vex heap (`grown` counts the mapping) or are freed with their wrapper. Not read in the code. The test is page `churn5000.html` below: no growth with the rounds.
- Not covered by `collect_due()`: native buffers that no heap cell shows. None found in the stress page. `add_external` has one caller, the parsed arena.

| Case (3 runs, instructions) | before | after |
|---|---|---|
| lh_400000_1 | 0.931 G | 0.931 G |
| lh_400000_800 | 4.774 G | 0.943 G (5.1x) |
| lh_1600000_1 | 3.617 G | 3.617 G |
| lh_1600000_800 | 19.041-19.059 G | 3.629 G (5.2x) |
| lh_1600000_800 at CPUQuota 25%, wall | 9.9 s | 5.7 s |
| churn_loop | 21.568 G | 21.570 G |
| churn_small | 12.617 G | 12.600 G |
| plain page | 0.049 G | 0.049 G |
| churn5000 (5,000 rounds of detached trees, blobs, canvases, listeners, images) | 5.095 G, peak RSS 32.8 MB | 4.925 G, peak RSS 36.3 MB |

Memory is bounded. Peak RSS of `churn5000.html?n=N`, base against after:

| rounds | 500 | 2,000 | 8,000 |
|---|---|---|---|
| base | 21.2 MB | 25.3 MB | 41.7 MB |
| after | 24.7 MB | 29.2 MB | 43.9 MB |

The difference is 2-4 MB and does not grow with the rounds. The page itself grows by about 2.7 KB per round in both builds (hypothesis: state that the page keeps per round, not the collector; not investigated). The 2-4 MB come from the heap trigger (8 MB minimum) replacing the fixed period. This row is above the 0.5% peak memory rule. It is a stress page, not an ordinary row.

## Tests

- `crates/vex/src/heap_dead_release_tests.rs`: mapped bytes fall at the end of the collection; live cells keep their content; allocation after it works and cells do not overlap; the dead cells of the next collection are counted once; fixed-cell blocks go back; a script page with WeakRef and FinalizationRegistry (targets cleared once, callback never runs, second collection frees no more blocks, live WeakRef still works). On the old code the three tests that count mapped bytes and the script test fail, and the others pass. Result after: 6 pass. `cargo +nightly miri test -p bare-vex --lib -- heap::dead_release_tests::`: 5 pass, the script test is ignored under Miri (200,000 objects).
- `t` for heap.rs: 55 `heap::` tests pass.
- `crates/bare/src/browser_loader_collect_tests.rs` (on the old code: 24 collections in the 800 empty rounds, so that test fails there; the other four pass): 800 empty timer rounds make at most 2 collections; script garbage, detached trees and listeners are still collected; a period of 10 still works. `browser_loader_tests`: 44 pass.

## Not tested

- Window shell (`bare`, live): the idle collection and `Page::tick` path. Fix 2 does not change it (its `rounds` restart at 0 each turn).
- Worker heaps, other realms, `bare-drive` ping-pong page (`wkm_1000`).
- Full test262 and the full cost matrix (the owner's session runs them).
- Idle trim for MCP sessions after a click that frees only part of its blocks: the partly live blocks stay resident until the next collection (`release_free_pages` runs as before).

## Noticed, not changed

- `release_free_pages` and `evacuate` still test `live == 0`. Hypothesis: both are now dead branches for blocks that `finish_mark` leaves in `unswept`. Kept: not checked for the blocks that `evacuate` creates.
- The per-round growth of about 2.7 KB in `churn5000.html`.
