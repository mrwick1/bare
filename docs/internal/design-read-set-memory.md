# Design: RAM holds only the read set (2026-11-30)

Status: proposal. The owner accepted the direction on 2026-11-30, including tier 3. No code is built. The owner reviews this document before any build.

## 1. Summary

- **Teams reads about half of the memory that Bare holds.** On main `c88f45f0`, Teams held 1,009–1,093 MiB at idle start. In 10 min of idle and 3 chat switches it touched 557–587 MiB of it. It never touched 455–536 MiB (section 2).
- **Chrome holds about the same as Bare today** (1,200–1,270 MiB on the same journey, earlier measure, one machine). A small cut does not make Bare a better choice than Chrome.
- **The design rule: RAM holds the read set. Every other byte has a home that the design gives it.** There are three tiers:
  1. **Hot**: the cells and tables that the app reads. They stay in RAM. Cells are placed by allocation site, so that cold cells do not share pages with hot cells.
  2. **Derived**: bytes that Bare can make again from bytes on disk. They are not kept: source text, parse facts, code that ran once, IndexedDB rows.
  3. **Cold app state**: cells that the app made and stopped reading. Their blocks keep their addresses, but their bytes go to a file of the tab. A touch brings a block back. The collector never reads a cold block.
- **Each part has prior art. The new part is one memory model across the engine, the collector and the storage.** It needs a non-moving heap, no JIT and one owner of the whole stack. Bare has all three. Chrome has none of them.
- **Target: Teams idle at about 450 MiB, under 40% of Chrome (hypothesis).** Step 0 (section 8) measures the size of each tier before any build.

## 2. Measurements

Read set, main `c88f45f0` with a probe, journey `teams-t13` (load, open a chat, 10 min idle, 3 chat switches), 3 runs, archMachine. The probe turns the collector off 30 s after idle start, so that only reads of the app and the host count. It reads the kernel page-idle bits of each resident page (`/sys/kernel/mm/page_idle`).

| MiB                                  | Run 1 | Run 2 | Run 3 |
| ------------------------------------ | ----: | ----: | ----: |
| Resident at idle start               | 1,009 | 1,042 | 1,093 |
| ... of it malloc and anonymous pages |   640 |   615 |   637 |
| ... of it JS heap blocks             |   307 |   365 |   406 |
| Touched in 10 min idle               |   561 |   518 |   486 |
| Touched in the last 4.5 min of idle  |   388 |   312 |   270 |
| Touched in idle and 3 switches       |     — |   587 |   557 |
| Never touched                        |     — |   455 |   536 |

- Run 1: the last switch reading came at process exit. It is not used.
- Of the never-touched pages, about 306–338 MiB are malloc and 112–178 MiB are JS heap blocks.
- With the collector off, the JS heap grew 500–775 MiB in 5 min of idle. Teams allocates about 2 MiB/s when it is idle.
- A page counts as touched when one byte of it is read. So the cold share of bytes is larger than the cold share of pages (hypothesis).
- The probe changes behavior: free cells of old blocks take new cells, so they count as touched. The first minute includes the end of the last lazy sweep.

Owner split of malloc (jemalloc, one run, 2026-11-29, before two leak fixes): source text ~95 MiB, compiled code ~97 MiB (hypothesis, after a probe correction), shapes ~75, IndexedDB rows ~70, parse facts ~40, feedback ~38, CSS ~23, images ~13.

Step 0 adds the owner of the never-touched bytes (section 8). Its results go in section 2.1.

### 2.1 Tier sizes (step 0)

One run (the owner asked for one run, 2026-11-30): main `c88f45f0` with a probe, `teams-t13`, archMachine. The probe stamps the last use of each unit (lazy compile or source read), each code (entry) and each IndexedDB row (read). It writes the sizes every 30 s. Idle starts 68 s after launch. The last dump is at 644 s.

| Owner (MiB)                              | Total | Cold                                    |
| ---------------------------------------- | ----: | --------------------------------------- |
| Source text (unique)                     |  87.6 | 45.7 not read since idle start          |
| Parse facts                              |  66.4 | 38.7 of units not used since idle start |
| Compiled code, did not run in last 5 min |       | 138.0                                   |
| Feedback of that code                    |       | 53.0                                    |
| Codes that never ran (stubs included)    |       | 23.0                                    |
| IndexedDB rows                           |  53.6 | 47.7 never read in the session          |
| JS heap blocks never touched (page idle) | 400.7 | 137 (112–178 in the read-set runs)      |

- Tier 2 candidates: about 346 MiB. Tier 3 candidates: about 137 MiB. Sum: about 483 MiB. The step 0 bar (400 MiB) passes in this run.
- "Did not run in the last 5 min" is not "ran once". The probe did not count calls per code. Step 2 needs that count.
- Code bytes are `Code::bytes`, the size of the `Code` record and its roots. A stub counts 56 B.
- The probe reads every code and every row each 30 s. So the touched share of malloc in this run is too high. Use the read-set runs of section 2 for touched pages.
- Two more runs (idle of 5 min, run in parallel, 2026-11-30) give the spread of the stable owners: source text 87.6–88.0 (cold 37.2–47.2), parse facts 66.4–66.6 (cold 34.9–39.8), IndexedDB rows 53.6 (never read 47.7–47.8), never-run codes 23.0.
- Cold code depends on the window. In run 3 (last dump 299 s after idle start), code and feedback that did not run since idle start: 95.6 + 33.2 = 128.8 MiB. In run 1: 191 MiB did not run in the last 5 min of a 10 min idle.
- With the low values, tier 2 is about 272 MiB. With tier 3 (112–178 MiB), the sum is about 384–520 MiB. The low end is under the 400 MiB bar. So step 1 and step 2 must measure their real cut before step 3 starts.

## 3. Where the bytes live today

| Owner          | Where                                                               | Lifetime                       |
| -------------- | ------------------------------------------------------------------- | ------------------------------ |
| JS cells       | 64 KiB blocks (`heap.rs`), mark bits in page 0                      | until a collection frees them  |
| Source text    | `Rc<str>` per unit (`script.rs`, `code_cache.rs`)                   | for the life of the realm      |
| Parse facts    | `Facts` per unit (`facts.rs`)                                       | for the life of the realm      |
| Compiled code  | `Codes` table, append-only (`codes.rs`)                             | for the life of the realm      |
| Feedback       | one `Feedback` per code (`interp_rt.rs`)                            | cleared by some collections    |
| Shapes         | `Shapes` tables (`shapes.rs`)                                       | freed when no object uses them |
| IndexedDB rows | `IdbStore` `BTreeMap` (`browser_idb.rs`); the log on disk is a copy | for the life of the process    |

Every owner keeps its bytes while they are reachable. No owner asks whether they are read.

## 4. The design

### 4.1 Tier 1: hot cells, placed by site

- Each allocation site (code index and pc) gets a temperature class from its history: the share of its cells that were read after their first collection.
- The allocator keeps one current block per size class and temperature. Cells of cold sites go to cold blocks. So a cold block holds only cells that are likely cold.
- Cost: one byte per site in the feedback, one extra current block per size class. No change to the cell layout.
- Prior art: allocation-site pretenuring (V8 AllocationSite). The difference: the goal is to keep pages free of hot cells, not to skip a young generation.

### 4.2 Tier 2: derived bytes are not kept

- **Source text.** Each script body is written once to an append-only file of the session. A unit keeps a span (offset, length), not the text. A lazy compile reads its function range with `pread`. `Function.prototype.toString` reads the span. Bodies with `no-store` go to the same private file. The file is deleted at session end.
- **Parse facts.** The pre-parser still checks the whole script for early errors. The unit keeps the facts of the top-level functions only. The facts of inner functions are made again when their parent compiles.
- **Code that ran once.** A code that ran once gives back its words and its feedback. A second call compiles it again from the span. This is a policy of tier 2, not a timer: a code that runs twice stays.
- **IndexedDB rows.** The store keeps the key and the offset of each row in the log. A read decodes the row from the log. The log is already written today (`browser_idb_log.rs`). Compaction must keep the offsets of live rows correct.

### 4.3 Tier 3: cold app state

- A **cold block** is a block that no app code read during the last window (step 0 sets the window, for example 60 s). The probe of section 2 shows that such blocks exist, but not yet how many after tier 1 placement.
- When a block goes cold:
  1. The collector computes a **summary** of the block: the list of pointers from its cells to cells outside the block, strong and weak edges apart.
  2. The bytes of the block, except page 0 (header and mark bits), go to a file of the tab, or to a compressed buffer (step 4 decides).
  3. The pages are given back to the OS (`madvise(MADV_DONTNEED)`) and protected (`PROT_NONE`).
- A **touch** of a cold block faults. The handler reads the block back to the same address, removes the protection and marks the block hot. A `Value` keeps its raw pointer. Identity, `===` and WeakMap keys do not change.
- **The collector never reads a cold block.** It treats each cell of the block as live and marks through the summary. This is correct without a write barrier: a write to a cold block faults first, so the block is hot again before the write. A hot block gets no summary.
- **Garbage in cold blocks.** A cold block can hold dead cells. A full collection that reads cold blocks runs only when the cold store grows past a budget, for example 25% since the last one.
- **Host access.** Host code reads cells through the engine API in user space, so a fault reaches the handler. A system call that gets a pointer into the heap (for example a `write` from an `ArrayBuffer`) gets `EFAULT` on a protected page. Each such host path must touch the range first. Step 3 lists the paths.
- **Windows.** The handler is a vectored exception handler. Step 3 covers it.

## 5. Options that were compared

| Option                                             | What it does                                                   | Expected gain on Teams idle                                      | Why not the choice                                                                                                |
| -------------------------------------------------- | -------------------------------------------------------------- | ---------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| A. Sealed generation (council rounds 9–10)         | Compress or drop any memory untouched for 60 s                 | ~300 MiB (hypothesis)                                            | It is a storage policy only. It does not stop the work that makes the bytes. It is part of tier 3 in this design. |
| B. Tier 2 only (council round 11, Fable)           | Do not keep bytes that disk can make again                     | 225–295 MiB (hypothesis)                                         | It cannot reach the never-touched JS heap, 112–178 MiB of app-made state.                                         |
| C. App shell image (council round 11, Opus)        | Map the state after app start from a file                      | unknown                                                          | It needs a deterministic point after app start. Not measured. Kept as a later option.                             |
| D. Moving generational collector (Chrome, Firefox) | Copy young survivors, compact old cells                        | small for RAM (`design-gc-generations.md`: at most ~23 MiB idle) | Raw pointers in `Value` and host code forbid moving.                                                              |
| **E. This design: tiers 1–3**                      | Place by site, do not keep derived bytes, move cold blocks out | ~600 MiB (hypothesis, section 6)                                 | —                                                                                                                 |

## 6. Budget

| MiB, Teams idle                        |      Today | Target (hypothesis) | Source of the cut              |
| -------------------------------------- | ---------: | ------------------: | ------------------------------ |
| JS heap blocks                         |       ~400 |                ~180 | tier 1 + tier 3                |
| Source, facts, once-run code, feedback |       ~270 |                 ~60 | tier 2                         |
| IndexedDB rows                         |        ~70 |                 ~10 | tier 2                         |
| Shapes, CSS, images, other malloc      |       ~350 |                ~200 | tier 3 for cold tables (later) |
| **Total PSS**                          | **~1,150** |            **~450** |                                |

Step 0 replaces each guess with a measure.

## 7. Web platform rules

- **Identity.** No cell moves. A `Value` keeps its pointer in every tier.
- **Order and side effects.** Tier 2 rebuilds only bytes that are a pure result of bytes on disk. Tier 3 restores the same bytes. No JS code runs at a restore.
- **Errors.** The early-error check of a whole script stays at load.
- **Timing.** A restore costs time on the first touch. The bar for a chat switch is 300 ms from click to visible (section 8).
- **Stack traces.** They keep `(code index, pc)`. A code index is never reused. A line comes from the span.

## 8. Plan

Each step has a kill test. A step that fails its test stops the plan at that step.

| Step | What                                                                                                                                  | Kill test                                                                                         |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| 0    | Probe (no feature): owners of the never-touched bytes; read stamps per unit, per code and per IndexedDB row; page-idle bits per block | Sum of tier 2 and tier 3 candidates under 400 MiB in any of 3 runs: stop the plan.                |
| 1    | Tier 2: source spans and top-level facts                                                                                              | Teams idle PSS falls by less than 80% of the measured source and facts share.                     |
| 2    | Tier 2: once-run code, IndexedDB rows by offset                                                                                       | A chat switch over 300 ms, or `interp_load` cost rows over the cost gate.                         |
| 3    | Tier 3 mechanism on one heap, with summaries, the fault handler and host paths                                                        | Restore of a 64 KiB block over 100 µs; any host path with `EFAULT`; Miri and the Windows VM fail. |
| 4    | Tier 3 on Teams: cold window, file or compressed store                                                                                | Net cut under 200 MiB, or a chat switch over 300 ms, or idle faults over 20 blocks/s.             |
| 5    | Tier 1: placement by site                                                                                                             | Cold share of blocks rises by less than 10 points.                                                |

Each step records its numbers in `docs/internal/progress/` and runs only the cost rows of the code it changes.

## 9. Risks

- **Switch thrash.** A chat switch can touch many cold blocks. Tier 1 placement and the 300 ms bar are the guard. This is the most likely kill.
- **Idle churn.** Teams allocates about 2 MiB/s at idle. New cells go to hot blocks. This design does not cut that CPU cost.
- **Host system calls.** Any missed host path gives `EFAULT`, not a fault. Step 3 needs a full list of the paths.
- **Summaries.** A summary costs memory. The bar: summaries under 10% of the cold bytes.
- **A file per tab.** The file holds page data. It lives in the private profile directory and is deleted at session end.
