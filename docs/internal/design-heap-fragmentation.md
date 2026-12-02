# Design: give back the memory of sparse heap blocks (2026-11-29)

Status: E2 built (2026-11-29), with the release after each collection, not only between tasks. Result: `progress/2026-11-29-heap-page-release.md`.

Owner request (2026-11-29): take the useful ideas of Ladybird's LibJS. Measure first, then write a design for each idea that passes the bar (5 MiB or 2% CPU). Measurements: `progress/2026-11-29-ladybird-ideas-measure.md`.

## 1. Summary

- **A quarter of the mapped JS heap is in blocks that are mostly empty.** On 46 public journeys, the Vex heap maps 293.9 MiB at its peak (sum of the medians of 3 runs). Small cells hold 82.1 MiB of it, and large objects 95.9 MiB.
- **Evacuation would free 71.0 MiB** (spread over runs 70.2 to 71.4). That is Ladybird's rule: per size class, move the live cells of the emptiest blocks into the free cells of the others, then unmap the emptied blocks.
- **Giving back the free 4 KiB pages inside blocks would free 47.3 MiB** (46.8 to 47.7), with no cell moved.
- The pages with the largest share: MDN (19.2 MiB mapped, 2.5 MiB live: 14.8 MiB by evacuation, 4.0 MiB by free pages), craigslist (12.8 and 4.1), substack (8.0 and 3.2).
- **Recommendation: E2 first.** Release the free pages of sparse blocks at idle collections. It gets two thirds of the evacuation gain with no change to the rules of pointers. Evacuation (E1) can follow later for the last 24 MiB, if a measurement after E2 shows it is still worth its risk.

## 2. How this was measured

- Machine: archMachine, shared with other agents. Memory counts only.
- Build: main `8c09b352` plus a probe (never shipped). After each collection (`Heap::finish_mark`), for each size class, the probe counts:
  - the blocks, the live bytes, and the empty blocks (the lazy sweep unmaps those already);
  - the evacuable blocks: the non-empty blocks, emptiest first, while their live cells fit into the free cells of the blocks that are left;
  - the free pages: each 4 KiB page of a non-empty block that no marked cell touches (the page with the block header never counts).
- Inputs: the 48 public journeys of `tools/drive/public`, live sites, each with a 20 s idle tail. curl-se and duckduckgo failed on all runs and are not counted.
- Runs: 3. The table gives the sum over the journeys of the median of each journey, at the collection with the largest mapped size.

| Item                                             | Peak (MiB) | Last collection (MiB) |
| ------------------------------------------------ | ---------: | --------------------: |
| Mapped (blocks, pooled blocks and large objects) |      293.9 |                 254.6 |
| Live bytes in small cells                        |       82.1 |                  88.4 |
| Large objects                                    |       95.9 |                  57.6 |
| Evacuable (Ladybird rule)                        |       71.0 |                  69.1 |
| Free 4 KiB pages in non-empty blocks             |       47.3 |                  44.9 |

For scale: the summed peak RSS of the same runs is 2,372.7 MiB, so the Vex heap is about 12% of it, and the evacuable part about 3%. On MDN the evacuable part is 22% of its 68 MiB RSS.

## 3. The current design

- `heap.rs`: blocks of 64 KiB (`pages::GRANULE`, the allocation unit of Windows), aligned to their size. The header holds the cell size and a mark bit for each cell. 16 size classes from 16 B to 8 KiB. A free list runs through the free cells (the first 8 bytes of a free cell point to the next one).
- `finish_mark` counts the live cells of each block. The lazy sweep of a block links its free cells, and unmaps a block with no live cell (4 empty blocks stay in a pool).
- The collector never moves a cell. A value holds the raw 48-bit address of its cell (`value.rs`).
- Cost: a block with one live cell holds 64 KiB until that cell dies.

## 4. How other engines do it

| Engine                 | What it does                                                                                                                                                                                                                                                                                                                                                                                                                          | Source                                                                                        |
| ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| Ladybird LibGC         | A collection that does not scan the stack may evacuate. Per allocator, the emptiest blocks go first, while their live cells fit the free slots of the others, within a byte budget. An edge that the marker visits through its slot is rewritten. An edge visited by value, or a root, pins its cell. A block that a pin kept is not taken again until one of the pinned cells dies. Identity hashes stay the same when a cell moves. | `Libraries/LibGC/Rust/src/{compaction,evacuation}.rs`, `identity_hash.rs` at `0656dae1`, read |
| V8                     | Mark-compact with evacuation of fragmented pages in the old generation; a moving young generation.                                                                                                                                                                                                                                                                                                                                    | From memory: to verify                                                                        |
| WebKit JSC             | Non-moving mark-sweep for most cells (conservative stack scan).                                                                                                                                                                                                                                                                                                                                                                       | From memory: to verify                                                                        |
| glibc malloc, jemalloc | Non-moving. They give back free pages with `madvise` (`MADV_DONTNEED` or `MADV_FREE`) and keep the address range.                                                                                                                                                                                                                                                                                                                     | From memory: to verify                                                                        |

## 5. Options

### E1: evacuate sparse blocks (Ladybird)

- **Data structures.** A forwarding word in each moved cell. A list of the slots that point into evacuated blocks, recorded during the mark. An identity hash in the cell header for every object that is a key of a `Map`, `Set` or weak table, because `bi_collections.rs` hashes an object by its address (`mix(k.bits())`).
- **Algorithm.** At an idle collection: choose the blocks (as the probe does), mark and record slots, give each moved cell a new cell in another block, rewrite the recorded slots, copy the cells, unmap the emptied blocks.
- **What it must update or pin.** Values in objects, records and ropes (the marker finds them in place, so they can be rewritten). Frame registers (walked in place). Then everything that the marker sees only by value: host roots, native frames, promise lists, the API state, shapes (prototype pointers), realm atom tables, intl state, shared memory blocks and host wrapper maps. In the first step all of these pin their cells.
- **Risk.** The rule of `roots.rs` already says that a cell pointer in a Rust local is stale after a collection. Code that breaks that rule works today when another reference keeps the cell alive. With moving, such code reads a freed cell. A stress mode (move every movable cell at each collection) must run the tests and the journeys before a default switch.
- **Complexity.** O(live cells in the chosen blocks + recorded slots). Memory: the slot list, and 4 B of hash for each hashed object.
- **Expected gain.** Up to 71.0 MiB summed, less the pinned cells (not measured).

### E2: give back the free pages of sparse blocks (recommended)

- **Data structures.** A 16-bit mask in each block header: one bit for each 4 KiB page that was given back.
- **Algorithm.** At an idle collection (between tasks, not in a task), after `finish_mark`: for each non-empty block, find the pages that no live cell touches. Give back each run of such pages (`madvise(MADV_DONTNEED)` on Linux, `MADV_FREE_REUSABLE` on macOS, `VirtualFree(MEM_DECOMMIT)` on Windows, through new calls in `bare_os::pages`). Set their bits. The sweep of the block links only the free cells of pages it kept. When a class has no free cell left, the allocator takes a given-back page of a block of that class (commit it on Windows), links its cells and clears its bit, before it maps a new block.
- **Why it is safe.** No cell moves. No pointer changes. The given-back pages hold no live cell, and nothing reads a free cell except the free list, which skips those pages.
- **Complexity.** O(cells of the sparse blocks) at an idle collection, which reads their mark bits anyway. One system call for each run of pages. A reused page costs one page fault.
- **Memory.** 2 B in each block header (it has room: to verify). The gain is resident memory; the address space stays.
- **Expected gain.** Up to 47.3 MiB summed at the peak (MDN 4.0, craigslist 4.1, substack 3.2). Page faults when the pages are used again: not measured.

### E3: smaller blocks inside the 64 KiB granule

- Four 16 KiB blocks in one granule, each with its own header and class. A sparse 16 KiB block strands less memory than a sparse 64 KiB block.
- It reduces the problem without a system call, but a granule still stays mapped while any of its four blocks lives. Headers grow from 1 to 4 for each granule. Gain not measured. E2 releases at 4 KiB, which is finer.

### E4: nothing

- 71 MiB is 3% of the summed RSS of the public journeys. On short pages the realm drops soon anyway. The gain matters for long-lived pages (Teams, WhatsApp, Gmail), which were not measured (section 7).

## 6. Plan

1. Probe on a long-lived page: the free pages and the evacuable blocks after 10 minutes of Teams idle (when the owner hold ends).
2. `bare_os::pages`: `release(addr, len)` and `reuse(addr, len)` on Linux, macOS and Windows, with tests.
3. E2 behind `BARE_HEAP_RELEASE=1`: the page mask, the release at idle collections, the sweep that skips released pages, the allocator that reuses a released page before it maps a new block. Tests: a block with released pages allocates again and the cells are zero or written before use; a page with a live cell is never released; the sweep never links a cell of a released page.
4. Measure: peak and idle PSS, and malloc in use, on the public journeys (3 runs); the cost rows of the heap.
5. Default on when the gain holds and the cost rows pass. Measure again to decide on E1.

## 7. Open questions

- Teams and WhatsApp were not measured, because another session works on the Teams login (owner hold, 2026-11-29).
- Large objects hold 95.9 MiB at the peak but only 57.6 MiB at the last collection. Their own slack (capacity that a growing array does not use) is not measured here.
- Should E2 also run at in-task collections when the heap stops growing? The first step does it at idle collections only, so a busy task pays no system call.
