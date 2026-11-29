# Design: a collector that does not walk old cells (2026-11-29)

Status: proposal. No code is built. The owner reviews it first.

Owner request (2026-11-29, brief of the GC agent, part 2): design a collector that frees new garbage and does not walk old, cold cells. Cause: `progress/2026-11-29-ram-working-set-e0.md`. First aid for the cause: PR #1180 (`progress/2026-11-29-idle-settle-gc.md`, in that PR).

## 1. Summary

- **The collector touches every live cell on each collection.** On Teams the page heap holds 103–131 MiB of live cells in about 410 MiB of resident blocks. A collection takes about 61 ms. Under a 250 MiB memory cap, the collector causes 51–65% of the idle major faults (E0, 1 run each).
- **Most of the idle cost was a policy bug, not a design limit.** On main `1348c3f3`, a 10 min idle on Teams ran 393, 402 and 408 page-heap collections. All came from one line (`browser_loader.rs:1701`). They cost 24.1–24.4 s of wall time, which is about 44% of the process CPU at idle (0.091 core, 3 runs; hypothesis: wall time of a collection is nearly all CPU). PR #1180 makes that line collect only when the heap asks. Measured on Teams, 3 runs: 0, 0 and 1 idle page-heap collections, idle CPU 0.057 core (-37%), idle PSS +2.9% and peak PSS +4.3%, because garbage now stays until the heap trigger.
- **The policy fix does not remove the design problem.** After it, a collection still marks all live cells, walks all feedback and all shapes, and then the lazy sweep and the allocator put new cells into free cells of cold blocks. E0 measured 4 such collections in 140 s of idle, and they caused about half of the idle faults under the cap. When no collection ran and new cells went to fresh blocks (E0 run fz1), idle major faults fell 25 times and CPU 5 times. That run is the upper bound of any design here.
- **Recommendation: sticky mark bits plus allocation into fresh blocks, built in 6 steps, each with a kill test (section 7).** A minor collection marks only new cells and the old cells that a write barrier recorded. It never reads an old cell that no barrier recorded. Full collections stay as they are today, and run when the old part has grown. The two cheaper parts come first because they also pay without a barrier: incremental feedback and shape walks (step 1), and the measurement of survival and of old-to-new stores (step 0).
- **The risk is the write barrier.** A pointer store into a cell needs a check. The stores go through a few choke points (section 6), and the cost on the `interp_load` rows is a hypothesis until step 2 measures it.

## 2. How this was measured, and what is not measured

- Teams numbers of E0 are quoted as they are in `progress/2026-11-29-ram-working-set-e0.md` (machine, runs and spread are there).
- Collections per idle: a release build of main `1348c3f3` with a temporary probe in `Browser::collect` (never shipped). It prints the call site and the wall time of each collection. Journey `teams-t13` (open, open a chat, 10 min idle, three chat switches), 3 runs, profile copy with a live login and no `sw.bin`. A collection that took 20 ms or more is counted as a page-heap collection (the probe could not read the heap size: `h_stats` returns zeros in `eng_new.rs`). Small heaps of workers take less than 20 ms.
- Not measured: how many new cells survive a collection (the generational hypothesis), and how many stores put a pointer to a new cell into an old cell. Both decide whether a young collection pays. They are step 0 of the plan.

| Teams, 10 min idle, main `1348c3f3` | Run 0 | Run 1 | Run 2 |
| ----------------------------------- | ----: | ----: | ----: |
| Page-heap collections               |   393 |   402 |   408 |
| Their wall time (s)                 |  24.1 |  24.4 |  24.2 |
| Idle CPU (cores)                    | 0.091 | 0.091 | 0.094 |

## 3. The current design

Files: `crates/vex/src/gc.rs` (mark), `heap.rs` (allocator and sweep), `shapes.rs`, `interp_rt.rs` (`Realm::collect`).

- **Heap.** Blocks of 64 KiB, aligned to their size, from the OS. 16 size classes from 16 B to 8 KiB. Larger cells have their own mapping. The block header holds one mark bit per cell (512 bytes for 64 KiB). A cell address with the low bits cleared is its block, so a mark needs no table.
- **Allocation.** Pop a free list that runs through the free cells. When the list is empty: sweep the next unswept block of the class, or take back a released page, or map a new block.
- **Mark.** A full, non-moving mark from all roots (`gc.rs`). The marker marks a cell before it pushes it. Time is linear in live cells and live edges. Memory is a work list in chunks of 256 entries. Records longer than 1,024 values are scanned in slices.
- **Roots.** The frames, the consts, the `state` roots, the persistent roots of the host, `Feedback::walk` for each code, the owners (`Roots::owners`, rounds of the host edges of marked wrappers) and the weak lists.
- **Shapes.** `Shapes::note_live` sets one bit for the shape of each marked object. `Shapes::finish_marks` then walks all shape nodes, frees those with no bit, marks the key atoms of the others and truncates the tables.
- **Sweep.** Lazy. A block is swept when its class needs cells. A block with no live cell leaves the class. A block with live cells puts its unmarked cells on the free list. `Heap::release_free_pages` (E2, PR #1178 and #1179) then gives back each 4 KiB page that no marked cell touches.
- **After the mark.** `Realm::collect` bumps the prototype epoch, walks all feedback again (`Feedback::collected`) and clears the caches when the shape epoch changed.
- **Trigger.** Bytes of cells that the allocator took since the last collection (`grown`). Due when `grown >= limit`. The between-task limit is the larger of 8 MiB and 1.75 times the live bytes. A task collects inside itself at the adaptive task limit (`roots::alloc_in_task`).

**Complexity of one collection.** Mark: O(live cells + live edges), and it reads each live cell once (header and value words). Feedback: O(feedback entries of all codes), twice (walk and collected). Shapes: O(shape nodes + table entries). Sweep: O(blocks) at once for the mark counts, then O(cells of the block) when a class sweeps it. Page release: O(blocks) over the mark words.

**What touches cold pages, by the fault counts of E0 (run pf1, 211,603 faults in 140 s of idle under the cap):**

| Code                                   |    Faults | Share | What it reads                                              |
| -------------------------------------- | --------: | ----: | ---------------------------------------------------------- |
| `Heap::sweep`                          |       31k |   15% | mark words and free-list links in dead cells               |
| `Marker::drain` and `Marker::cell`     |       45k |   21% | every live cell                                            |
| `Shapes::finish_marks`                 |       21k |   10% | all shape nodes and tables (malloc memory, not cell pages) |
| `Feedback::walk`                       |       20k |    9% | all feedback vectors (malloc memory)                       |
| `raw_collect`, `Realm::collect`        |       20k |    9% | feedback again, caches                                     |
| Allocation into old blocks (free list) | not split |       | the free cells that are scattered in cold blocks           |

The two walks over malloc memory (about 19%) do not depend on cells at all. A cell-only design does not remove them.

## 4. How other engines do it

I read the pages below through a fetch tool that summarizes the page. The quotes are the summary's, not checked against the page text. Mark each claim "to verify" before it goes in a PR.

| Engine / paper         | What it does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | Source                                                                                                        |
| ---------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| V8 (Orinoco)           | Young generation in two semi-spaces. The scavenger copies live cells to a fresh page, so the young generation has no fragmentation. A cell that survives two scavenges goes to the old generation. A write barrier keeps a list of old-to-new references as extra roots. Parallel scavenging cut main-thread young GC time by 20–50%.                                                                                                                                                                                                                                                                                                                                                                          | `https://v8.dev/blog/trash-talk`                                                                              |
| SpiderMonkey           | Nursery with bump allocation. Minor GC scans only the nursery and tenures survivors. A store buffer logs tenured-to-nursery edges (write barrier). Minor GC time depends on the new edges, not only on live nursery cells. The post says the barrier "does slow down normal heap access a little". A micro-benchmark with a 10 M element heap stayed at 6 ns per iteration with the generational GC, against 15–27 ns without.                                                                                                                                                                                                                                                                                 | `https://hacks.mozilla.org/2014/09/generational-garbage-collection-in-firefox/`                               |
| JavaScriptCore Riptide | Non-moving, 16 KiB blocks with one size class each, mark bits in the block header. Generations by sticky mark bits: an eden collection does not clear the mark bits, so surviving cells count as old. A full collection clears them (by versioning, with no scan). Each object header holds a cell state (new, old, old-and-remembered). The barrier after a store is `if (object->cellState == Old) remember(object)`. A remembered old cell is visited again in the next eden collection. Riptide reuses the same check as its concurrency barrier. The post gives about 5% during GC and 0% when no GC runs for the unified barrier (a figure for the unified barrier, not for the plain generational one). | `https://webkit.org/blog/7122/introducing-riptide-webkits-retreating-wavefront-concurrent-garbage-collector/` |
| Ladybird LibGC         | No generation, no write barrier, no nursery in `Heap.cpp` (I read the first 100,000 of 115,032 characters; to verify in the rest and in other files). Whole-heap mark. Incremental sweep in 5 ms slices every 16 ms. Optional evacuation of sparse blocks. A collection starts when the bytes allocated since the last one pass a threshold: at least 32 MiB, and the marked bytes times a growth factor of 2 to 8, tuned to about 10% of the run time. An idle timer every 4 s collects when garbage is 25% of live, within 2% of the run time.                                                                                                                                                               | `https://raw.githubusercontent.com/LadybirdBrowser/ladybird/master/Libraries/LibGC/Heap.cpp`                  |
| Sticky mark bits       | Demers, Weiser, Hayes, Boehm, Bobrow, Shenker, "Combining Generational and Conservative Garbage Collection: Framework and Implementations", POPL 1990. A mark-sweep collector that does not reset the mark bits between some collections. A partial collection marks from the roots, from modified marked objects, and from marked objects on dirty cards. A full collection clears the bits first. (Summary of a search result, to verify against the paper.)                                                                                                                                                                                                                                                 | `https://dl.acm.org/doi/pdf/10.1145/96709.96735`                                                              |
| Immix                  | Blackburn and McKinley, PLDI 2008. A mark-region collector: 32 KB blocks of 128-byte lines, bump allocation into the holes of free lines, marks per object and per line, opportunistic defragmentation. The paper also gives an in-place generational variant on sticky mark bits (from a search summary, to verify).                                                                                                                                                                                                                                                                                                                                                                                          | `https://dl.acm.org/doi/10.1145/1375581.1375586`                                                              |

Two lessons that I take from this:

1. The engines that keep their cells in place (JSC, and Immix in its generational variant) use sticky mark bits. That fits Vex: a `Value` holds a raw 48-bit address (`value.rs`), and Rust code holds cell pointers.
2. The engines pay for the young generation with a write barrier on every pointer store, and say so (SpiderMonkey, JSC). Ladybird, which has the same goal as bare (a small browser), chose none and tunes the trigger instead.

## 5. Options

Numbers for "expected gain" use the Teams numbers of E0 and section 2. Each gain is a hypothesis until the kill tests of section 7 run.

### Option D: policy only (fewer collections)

- **What.** Collect at a settle only when the heap asks. This is PR #1180. Optional next steps in the same direction: Ladybird's idle rule (collect when garbage passes 25% of live), a larger trigger factor.
- **Data structures.** None new. The trigger is `grown >= limit`.
- **Complexity.** Unchanged per collection. The number of collections falls from every 1.5 s of idle to one for each 80–100 MiB that the page allocates (E0: 4 in 140 s).
- **Memory layout.** Unchanged.
- **Expected gain on Teams.** Measured in PR #1180 (Teams, 3 runs): idle page-heap collections from 393–408 to 0–1 in 10 min, idle CPU -37%, CPU of the whole run -22%. The cost: Teams idle PSS +37 MiB (+2.9%) and peak PSS +58 MiB (+4.3%). Idle faults under the 250 MiB cap were not measured after the change (hypothesis: about half fewer, from E0). No gain for the collections that growth causes: the 148 page-heap collections of the 122 s load, and the 48 of the 24 s of three chat switches (E0).
- **Limit.** A larger trigger gives fewer collections but a larger heap, which is the opposite of the goal.

### Option A: sticky mark bits (non-moving generational) with a write barrier

- **What.** The mark bit of a cell says "old". A minor collection does not clear the mark bits. It marks from the roots and from the remembered old cells, and it skips every cell that is already marked. A full collection clears the mark bits first, as today.
- **Data structures.**
  - One header flag `F_REMEMBERED` (the header has 24 free flag bits, `cell.rs`). The "old" state is the mark bit in the block header, or a second flag set when a cell is marked (JSC puts the state in the cell; the barrier then reads a cache line that the store touches anyway).
  - The remembered set: a vector of cell addresses. A cell is pushed once (the flag stops a second push).
  - The new-entry log for feedback and shapes (option C), so a minor collection walks only what changed.
- **Algorithm (minor).** Start: keep the mark bits. Roots: as today, plus the remembered set. Mark: pop a cell, trace its edges, mark the targets that are not marked yet. A marked cell (old) is not pushed and not read. After the mark: clear the `F_REMEMBERED` flag of the remembered cells that no longer point to a new cell (or clear all and let the next stores record again). Sweep: only the blocks that the allocator filled since the last collection. A cell that died young is unmarked, so it is freed. An old dead cell stays until the next full collection.
- **Complexity.** Minor: O(new live cells + their edges + remembered cells + roots + new log). Full: as today. Barrier: O(1) per pointer store.
- **Memory layout.** Unchanged blocks and cells. One flag bit. The remembered set is small (hypothesis: below 1% of live cells, step 0 measures it).
- **What stays hot.** The new cells and the blocks that hold them. The old cells that no barrier recorded are not read, so their pages stay cold, except where a free cell of an old block is reused: the allocator then writes into the hole of an old block, and the page of that hole becomes hot. This is why option B is added.
- **Expected gain on Teams.** If survival of new cells is low, a minor collection reads about the new cells (an 8 MiB trigger gives at most 8 MiB of new cells) instead of 103–131 MiB: 10–15x fewer cell reads and a proportional fall of the mark time (a 61 ms collection becomes a few ms; hypothesis). The feedback and shape walks (19% of faults) stay until option C.
- **Cost.** The barrier. Hypothesis: for a store of a number, one tag test (the value is not a pointer: no more work). For a store of a pointer: load the header of the target cell, test two flag bits, branch. About 3–5 instructions per pointer store, 1–2 per other store. The rows `objects`, `closures` and `calls` of `interp_load` are the ones that store the most. My guess is +0.3% to +1.5% instructions on them. Step 2 measures it.
- **Risk.** A store that has no barrier makes a young cell unreachable for the minor collection, and the collector frees a live cell. The failure is silent (see `design-gc-in-call.md`, section 1: a missed root killed a `load` chain and the journey still ended `ok:true`). A checker is part of the plan (section 7).

### Option B: allocate new cells in fresh blocks only (a nursery of blocks)

- **What.** The generation is the block, not the mark bit. The allocator fills only young blocks. A minor collection treats every old block as live and not to be read. Survivors stay in place: a young block that holds survivors becomes old as a whole. `release_free_pages` (E2) gives back its dead pages.
- **Data structures.** One bit in the block header: young or old. The remembered set as in option A. The barrier tests the block of the target cell (`addr & !(BLOCK-1)`, then the header bit) instead of a header flag of the cell.
- **Algorithm.** As option A for the mark. The sweep of a minor collection looks only at young blocks. A young block with no live cell goes back to the pool at once. Old blocks are swept only in a full collection, and their free cells join the free lists of the old blocks only then (so new cells never go into old holes).
- **Complexity.** As option A. The allocator maps or takes pooled blocks more often: about 128 blocks for each 8 MiB of allocation. A pool larger than `POOL_KEEP = 4` avoids the map calls and the page faults of fresh pages (hypothesis: each fresh 4 KiB page costs one minor fault, about 2,000 faults per 8 MiB).
- **Memory layout.** Young blocks, old blocks. A young block with 3% live cells keeps 2–3 live pages after E2 and gives back the rest. Fragmentation of the old part grows with each minor collection (hypothesis: bounded by the full collection, which sweeps old blocks and reuses their holes).
- **Expected gain on Teams.** Together with A, the idle work stays inside the young blocks and the roots. The best case is the frozen run of E0 (idle major faults 6,103/s to 240/s under the cap, CPU 0.27 to 0.05 core). Real gain is below that, because full collections remain and the roots are still walked.
- **Cost.** The barrier reads the header page of the block of the stored-into cell. That page is the first page of each 64 KiB block (16 pages). A store makes it hot, so it adds at most one resident page for each block that is written to.
- **Without A it does not work.** Without the remembered set, old cells that point to new cells are not seen.

### Option C: incremental feedback and shape walks

- **What.** Make the work that does not depend on cells depend on what changed.
  - `Feedback::walk` marks `names` (canonical atoms), `lits` (literal shapes) and `tmpl` (template objects) of every code, then `Feedback::collected` walks all codes again. Keep a log of entries that were added since the last collection. A minor collection marks only the log. A full collection walks all entries as today.
  - `Shapes::finish_marks` frees shapes that no marked object used. Run it only in a full collection. A minor collection keeps every shape.
- **Data structures.** A `Vec` of new feedback entries (code index, kind, index). A "minor" flag in `Shapes::note_live`.
- **Complexity.** From O(all feedback + all shapes) per collection to O(new entries). The full collection keeps the old cost.
- **Memory layout.** Unchanged.
- **Expected gain on Teams.** Up to 19% of the idle faults under the cap (`Feedback::walk` 9%, `Shapes::finish_marks` 10%, run pf1) plus the second feedback walk in `Realm::collect` (part of the 9% of `raw_collect` and `Realm::collect`). The CPU gain per collection is not measured. It stands alone: it needs no barrier and no sticky bits if the collections stay full, because a full collection can skip the shape walk when nothing was freed (to verify).
- **Limit.** It does not touch the mark (21%) or the sweep (15%).

### Comparison

| Option         | Removes                                     | Barrier | Expected effect on Teams idle (hypothesis)                     | Risk                                              |
| -------------- | ------------------------------------------- | ------- | -------------------------------------------------------------- | ------------------------------------------------- |
| D policy       | most collections of idle                    | no      | idle collections 400 to about 4; about half of the idle faults | none                                              |
| C incremental  | the walks of feedback and shapes            | no      | up to 19% of idle faults; CPU not measured                     | a shape that is never freed in a minor collection |
| A sticky bits  | the read of old cells in a collection       | yes     | mark time from the live set to the new set (about 10x)         | a missed barrier frees a live cell                |
| B fresh blocks | the writes into old blocks by the allocator | yes     | with A: near the frozen run (25x fewer idle faults)            | block churn, a pool, fragmentation                |

D is done by PR #1180. C is the cheapest next step and A needs it. A without B leaves the allocator writing into old holes. B without A is unsound.

## 6. The write barrier

A store of a `Value` into a heap cell. Counts are from `grep` on `crates/vex/src` in main `1348c3f3` (non-test code), 2026-11-29.

The stores go through these functions. A barrier in each one covers the callers.

| Function (file)                                                                                                 | Callers                              | What it stores                                                          |
| --------------------------------------------------------------------------------------------------------------- | ------------------------------------ | ----------------------------------------------------------------------- |
| `Obj::set_slot` (`object.rs:712`)                                                                               | 118 calls in 28 files                | a property value into an inline or overflow slot                        |
| `Obj::set_inline_slot` (`object.rs:729`)                                                                        | 31 calls in 3 files                  | a slot of a fixed-shape object (generators, etc.)                       |
| `Obj::set_pslot` (`object.rs:645`)                                                                              | 4 calls in 1 file                    | the two inline slots of a promise                                       |
| `Obj::set_element` (`object.rs:946`)                                                                            | 11 calls in 6 files                  | an array element (dense or sparse record)                               |
| `Rec::put` (`object.rs:277`)                                                                                    | 13 calls, all in `object.rs`         | one word of a `Slots` or `Elements` record                              |
| `WeakTab::set_val` and entry writes (`weaktab.rs:138`, `:178`)                                                  | 2 calls of `set_val`, 4 entry writes | the key and value of a `WeakMap` entry                                  |
| Pointer to a record: `set_elems`, the overflow pointer writes (`object.rs:532`, `:751`, `:760`, `:815`, `:864`) | within `object.rs`                   | an old object that gets a new `Slots` or `Elements` record (growth)     |
| `Ctx::copy` and `SetCtx`, `InitCtx`, `SetGlobal` handlers (`interp.rs`)                                         | to verify in step 2                  | closure contexts and the global slot                                    |
| Shape prototype edge (`Obj::set_proto`, `object.rs:675`)                                                        | 1                                    | a shape node (not a cell) names a prototype cell: a root, not a barrier |

Other stores that need a decision in step 2:

- **Copies of values.** `ptr::copy` of records (`object.rs:1003`, `:1032`: sparse record insert and remove). The values stay in the same cell, so only a new pointer from an old record to a new cell needs a barrier, and these copies move existing edges.
- **Host structures.** The host (`crates/bare`) keeps Values in Rust structures and the collector reaches them through `Roots::owners`. An owner that is old and marked but got a new edge needs a dirty flag. The number of such structures is not counted: to verify in step 5. A grep of `crates/` outside `vex` found only 2 calls of `set_slot`, `set_element` or `set_inline_slot`, so the host mostly stores through the API of `bare-js-api` (to verify).
- **No barrier needed.** Registers and frames (roots, walked in every collection). A store into a cell that was allocated in the same task with no collection between (design-engine-rewrite.md, 6.10 item 17, with the correction of round 2: a literal can run JS and collect).

Cost, hypothesis: a pointer store adds a tag test, a header load, a two-bit test and a branch. A store of a number or a boolean adds the tag test only. The fast paths of the interpreter (`SetField`, `SetFieldI`, `SetElem`, `SetCtx`) are the rows that pay. Step 2 builds the barrier with no use and measures `interp_load` rows (`objects`, `closures`, `calls`, `loopfn`, `fib`) at both allocators. Rule of the repo: +0.5% per row, or within +0.5% at `codegen-units=1`.

## 7. Recommendation and build plan

**Recommendation: build sticky mark bits with allocation into fresh blocks (A plus B), preceded by C, and only if step 0 shows that new cells die young.** Prefer the design that makes the work unneeded: A and B stop the collector from reading old cells at all, where D and C make that read cheaper or rarer.

Each step ends with a kill test. If it fails, stop and report the numbers. A negative result is a result.

| Step | Work                                                                                                                                                                                                                                                                                                                                                                                                                                                                | Kill test                                                                                                                                                                                                                      |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 0    | Measure, no product code. For Teams, Outlook and WhatsApp (idle and active): the bytes allocated since the last collection and the bytes of those cells that the next collection finds live; and a counting-only barrier build that counts the stores of a pointer to a cell that was allocated since the last collection into a cell that was not (the remembered set size per collection).                                                                        | Stop A and B if more than 30% of new bytes survive, or if the remembered stores exceed 10% of the new live cells. D and C stay.                                                                                                |
| 1    | Option C: a log of new feedback entries, `finish_marks` only in full collections, a single feedback walk after a collection. No barrier.                                                                                                                                                                                                                                                                                                                            | Stop C if idle major faults under the 250 MiB cap (E0 method, 3 runs) do not fall by 15%, or if the time of a collection does not fall by 10% on Teams.                                                                        |
| 2    | The barrier at the choke points of section 6, with no use: the remembered set fills and is cleared by each full collection.                                                                                                                                                                                                                                                                                                                                         | Stop if any `interp_load` row grows by more than 2% instructions at `codegen-units=1` under both allocators. A row between 0.5% and 2% goes to the debt list of the rapid mode.                                                |
| 3    | Minor collections with sticky mark bits: skip the clear, mark from roots and the remembered set, sweep only the blocks that the allocator filled. Full collection every time the old part has grown by the old trigger. A heap checker (a debug build): after each minor collection, run a full mark on a copy of the mark bits and fail if a cell that the full mark reaches was freed. The existing `verify.rs` checks bytecode only, so the checker is new work. | Stop if the checker fails once on `t`, the test262 subset or the public journeys with a minor collection at every safepoint. Stop if a minor collection on Teams idle does not take at most a third of the time of a full one. |
| 4    | Option B: the allocator fills only young blocks. A young block with a survivor becomes old, E2 gives back its dead pages. A pool of 16 blocks.                                                                                                                                                                                                                                                                                                                      | Stop if idle PSS or peak PSS of the public journeys grows by more than 2%, or if idle major faults under the cap do not fall by 5 times on Teams (E0 method, 3 runs).                                                          |
| 5    | The host: a dirty flag for the owners (DOM wrappers and listeners) that get a new edge, so a minor collection traces only the dirty owners.                                                                                                                                                                                                                                                                                                                         | Stop if a DOM journey with a minor collection at every safepoint loses a wrapper or a listener (the checker of step 3 must pass on the journeys of `tools/drive/public` and the Teams journey).                                |

Interplay with page release (E2, `heap.rs`): `release_free_pages` runs after each collection over all blocks. In a minor collection it must look only at the blocks that were swept, or it reads every block header again. Another session owns that code, so step 3 starts after that work merges.

## 8. Open questions

- Is the generational hypothesis true for Teams? Step 0 answers it. This document does not know.
- Does Teams keep a large old set that changes? If the old live set is large and always changes (an event loop that rewrites a big store), the remembered set is large and A gains little.
- Can a minor collection skip `Atoms::sweep`, the weak lists and `Roots::weak`? They cost O(entries) and are not in the fault table by name (to measure in step 1).
- Block granularity of tenuring (B) against cell granularity (A): a cell that survives one collection goes old at once in A. JSC and V8 age a cell for two collections before they promote it. Aging needs a count bit in the cell. Not in this design.
- Idle collection policy of Ladybird (collect at 25% garbage, within 2% of the time) could replace the trigger of Vex at idle. It is a policy and belongs to option D.
