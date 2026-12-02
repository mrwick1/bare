# Design: Teams idle at 600–700 MiB

Status: proposal. On 2026-11-30 the owner accepted the target of 600–700 MiB PSS for an idle Teams tab, and this plan. No code of the plan is built. The owner reviews this document before any build.

## 1. Summary

- **Today:** Teams idle PSS is 1,031–1,134 MiB, and peak PSS is 1,082–1,381 MiB (main `573b0f2e`, 3 runs). Chrome takes 1,200–1,270 MiB on the same journey (earlier measure, one machine).
- **Target:** 600–700 MiB at idle, about half of Chrome. The earlier target of 450 MiB is not reachable. The live JS heap alone is 275–367 MiB (section 2.2).
- **Why earlier trims gave only 20–60 MiB:** in idle plus 3 chat switches, Teams touches 557–587 MiB of pages. Live cells are spread thin over pages. Eviction of cold pages cannot pass that floor. The data must get denser, or Bare must stop keeping it.
- **The plan has 5 steps:**
  1. evacuate sparse heap blocks, with a hot/cold split;
  2. spill the dense cold blocks;
  3. drop cold parse facts;
  4. a flat code format, so that cold code and feedback can leave RAM;
  5. 32-bit pointer compression.
- **Expected result:** about 660–770 MiB after step 4, and about 575–705 MiB after step 5 (section 5). Step 5 is the only step that cuts the peak live set.

## 2. Measurements

All runs: archMachine, journey `teams-t13-5m` (load, open a chat, 5 min idle, 3 chat switches), `measure-teams.sh`. Idle PSS is the mean of the last 30 s of the idle step.

### 2.1 Read set (main `c88f45f0`, 3 runs, 10 min idle)

The probe turned the collector off 30 s after idle start. It read the kernel page-idle bits of each resident page.

| MiB                                      | Run 1 | Run 2 | Run 3 |
| ---------------------------------------- | ----: | ----: | ----: |
| Resident at idle start                   | 1,009 | 1,042 | 1,093 |
| Touched in 10 min idle                   |   561 |   518 |   486 |
| Touched in the last 4.5 min of idle only |   388 |   312 |   270 |
| Touched in idle and 3 switches           |     — |   587 |   557 |
| Never touched                            |     — |   455 |   536 |

A page counts as touched when one byte of it is read.

### 2.2 The JS heap (main `573b0f2e`, 3 probe runs)

After each collection, and after the free pages go back to the OS, each heap logs four things:

- the live bytes (marked cells);
- the resident bytes of its small blocks (`mincore`);
- its large objects;
- a histogram of block occupancy.

Only heaps that are still alive are counted. Run 1 used an upper bound for resident bytes. Runs 2 and 3 used `mincore`.

| At idle end, MiB               |   Run 1 | Run 2 | Run 3 |
| ------------------------------ | ------: | ----: | ----: |
| PSS                            |   1,031 | 1,134 | 1,091 |
| Live JS (small + large)        |       — |   275 |   367 |
| Resident JS (small + large)    |       — |   513 |   609 |
| Resident − live (small blocks) | 133–176 |   238 |   242 |
| Blocks under 50% full          |       — |   61% |   50% |
| Everything outside the JS heap |       — |  ~620 |  ~480 |

- **Fragmentation is ~240 MiB** in both exact runs. Live cells pin pages that are mostly free.
- **Live JS at the PSS peak is 453–479 MiB.** The peak comes early in the idle step, while Teams still settles after the load.
- **Idle PSS is flat.** In the last 200 s of idle, PSS moves by 3–25 MiB. Garbage between collections reuses free cells in resident pages. So a tighter collection trigger does not cut idle PSS. That lever is dropped.

Resident and live bytes by occupancy bucket, run 3, idle end (bucket 0 = 0–10% full):

| MiB      |   0 |   1 |   2 |   3 |   4 |   5 |   6 |   7 |   8 |   9 |
| -------- | --: | --: | --: | --: | --: | --: | --: | --: | --: | --: |
| Resident |  50 |  43 |  58 |  41 |  50 |  63 |  54 |  53 |  60 | 101 |
| Live     |   3 |  10 |  17 |  16 |  23 |  36 |  35 |  40 |  51 |  96 |

Live bytes by cell layout, run 3, idle end (cell room, large objects included):

| Layout                        |     MiB |     Cells | Mean B |
| ----------------------------- | ------: | --------: | -----: |
| Object                        |     129 | 3,046,249 |     44 |
| Slots (out-of-line props)     |      83 |   808,344 |    108 |
| Elements (array storage)      |      38 |   747,216 |     53 |
| Indexed (arrays, `arguments`) |      26 |   866,701 |     31 |
| WeakTable                     |       2 |     3,641 |        |
| OneByte strings               |      61 |   847,579 |        |
| TwoByte strings               |      14 |    14,958 |        |
| Blob (RegExp programs)        |      10 |     6,164 |        |
| **Total**                     | **365** |           |        |

Layouts of `Value` slots hold 278 MiB (76%). Each cell has an 8-byte header that does not shrink: 5.47 M headers take about 44 MiB.

### 2.3 Owners outside the JS heap (main `c88f45f0`, 1 run plus spread)

| Owner (MiB)                                   | Total | Cold                                             |
| --------------------------------------------- | ----: | ------------------------------------------------ |
| Source text (now in an mmap file, #1188)      |  87.6 | 37–47 not read since idle start                  |
| Parse facts                                   |  66.5 | 35–40 of units not used since idle start         |
| Compiled code that did not run                |       | 96 since idle start; 138 in the last 5 min of 10 |
| Feedback of that code                         |       | 33 since idle start; 53 in the last 5 min of 10  |
| Codes that never ran (stubs included)         |    23 |                                                  |
| IndexedDB rows (now read from the log, #1187) |  53.6 | 47.7 never read                                  |

### 2.4 What we built, and the result

| Change                                        | Result on Teams idle                                  |
| --------------------------------------------- | ----------------------------------------------------- |
| #1187 IndexedDB rows read from the log        | −21 MiB idle, −69 MiB peak                            |
| #1188 source text in an mmap file             | about −40 MiB idle                                    |
| #1190, #1191 cold blocks (`BARE_COLD=1`, off) | −61 MiB idle, +45 MiB peak (3 runs); bar was −100 MiB |
| Flush of leaf bytecode (not merged)           | +12–20 MiB worse: 41% recompiled, kept scope chains   |

The cold blocks were sparse. Each cold block kept page 0 and a summary, and many of its pages were free already. Step 2 of this plan makes cold blocks dense first.

## 3. The plan

Each step has a kill test. A step that fails its test stops at that step. Weeks are estimates for one engineer (hypothesis).

| Step | What                                               |      Idle cut, MiB |        Peak cut, MiB | Weeks | Kill test                                                           |
| ---- | -------------------------------------------------- | -----------------: | -------------------: | ----: | ------------------------------------------------------------------- |
| 1    | Evacuate blocks under 50% full, cold pages apart   |            150–170 |                 ~100 |     5 | A pause over 300 ms at idle, or a pointer that the audit cannot fix |
| 2    | Spill the dense cold blocks of step 1              | 55–75 (hypothesis) |                    0 |   1.5 | Net cut under 40 MiB                                                |
| 3    | Drop the cold parse facts, parse again on use      |              35–40 |                35–40 |   1.5 | A chat switch over 50 ms slower                                     |
| 4    | Flat code format; cold code and feedback leave RAM |            120–145 |   20–30 (hypothesis) |     7 | Cold code + feedback under 90 MiB in the probe                      |
| 5    | 32-bit pointer compression                         | 70–85 (hypothesis) | 110–140 (hypothesis) |    10 | `interp_load` over +10%, or a chat switch over 75 ms slower         |

### 3.1 Step 1: evacuate sparse blocks

- **When:** at idle, in a collection that the host starts between tasks. Then no script frame and no host call runs. The roots are the realm fields, the handle stack, the persistent slots, the host owners and the queued jobs.
- **What:** blocks under 50% full are candidates. The collector copies their live cells into new blocks and leaves a forwarding address in each old cell. Then it fixes each pointer that names a candidate. Cells from pages that the app did not touch since the last idle collection go to cold blocks. The others go to hot blocks. The temperature is per page (page-idle bits or our cold-block faults), not per cell.
- **Gain:** run 3 measured 243 MiB resident and 70 MiB live in blocks under 50% full. So the gain is about 170 MiB at idle. Blocks under 30% full give about 120 MiB.
- **Not moved:** strings that are atoms, the realm's own objects (prototypes, `global`), and cells in weak tables. Their blocks are pinned. Hypothesis: pinned blocks take a small part of the 243 MiB. The first build must measure it.

### 3.2 Step 2: spill dense cold blocks

The mechanism of #1190 and #1191 is reused. After step 1, a cold block holds only cells from cold pages, and it is full. Page 0 and the summary cost less per spilled byte. The hypothesis is that 20–30% of the live cells are cold at idle. The read set shows that the JS heap pages touched in the last 4.5 min of idle are 89–130 MiB.

### 3.3 Step 3: cold parse facts

A unit whose functions did not compile since idle start gives back its parse facts. A lazy compile of that unit runs the pre-parser again on its source span. The source is already in the mmap file.

### 3.4 Step 4: flat code

- Today a `Code` is a struct of about 12 `Vec`s, `Rc` scope levels and `Str` atoms. One function is many small malloc chunks.
- In the flat format, a code is one byte buffer with offsets, and atoms are indexes into a table of the realm.
- The buffers live in a private mapped file of the session. Cold pages leave RAM with `MADV_DONTNEED` and come back from the file. Feedback lives in its own slab, and a cold slab is dropped. The interpreter refills it.
- No code is read across sessions. The rule of 2026-11-22 requires a full verify of a code unit from disk.

### 3.5 Step 5: pointer compression

- A `Value` becomes 32 bits: a small integer, or an offset into a 4 GiB cage of the heap. A double that does not fit gets its own cell.
- Layouts of `Value` slots are 278 MiB at idle (76% of live). Without the headers, 234 MiB are 8-byte words. Halving them saves about 117 MiB before size-class rounding and boxed doubles. The estimate after those costs is 90–115 MiB. After the overlap with steps 1 and 2, it is 70–85 MiB.
- Each read of a pointer adds a base. The CPU cost is not measured. A micro benchmark comes first.

## 4. Week-1 checks

### 4.1 Pause of one collection

Three runs on `573b0f2e` with a probe. Two of them ran in parallel. The pause is the wall time of `Realm::collect`, with the release of free pages. The lazy sweep runs later and is not in it.

| ms                             |  Run 1 |  Run 2 |  Run 3 |
| ------------------------------ | -----: | -----: | -----: |
| Heaps over 50 MiB live: p50    |     82 |     83 |     82 |
| Heaps over 50 MiB live: max    |    193 |    189 |    191 |
| Per MiB of live bytes: p50     |   0.76 |   0.77 |   0.76 |
| Idle step (5 min): collections |    621 |    685 |    670 |
| Idle step: sum of pauses       | 36.8 s | 43.0 s | 40.6 s |

- **One pause is under 200 ms.** The old "0.8 s" figure was a sum, not one pause.
- An evacuation adds a copy and a fix-up pass. At 0.76 ms per live MiB for the mark, an evacuation of ~70 MiB of live cells (section 3.1) fits the 300 ms bar only if the copy costs less than ~1.5 ms per MiB (hypothesis).
- **Idle collections cost ~13% of one core.** One heap collects every ~0.5 s with almost no garbage. Hypothesis: the `expect js` check of the test harness runs in that realm about 170 times per second. A user does not do that. This must be verified before it is called a cost of Teams.

### 4.2 Audit of raw cell pointers (code read, `573b0f2e`)

Evacuation must fix every place that holds the address of a moved cell. The audit found these kinds of places:

| Place                | How it holds the address                                                             | What evacuation needs                                                                    |
| -------------------- | ------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------- |
| Cells of the heap    | `Value` and pointer words in slots, elements, contexts                               | Fix in place. The collector already scans them (`trace_cell`, `scan` with `*mut Value`). |
| Realm roots          | Fields such as `global`, the prototypes, `consts`, the `k_*` atoms (`interp_rt.rs`)  | Pin these cells, or pass the root slots by address.                                      |
| API roots            | Handle stack, scope, persistent slots, host call windows (`api.rs` `ApiState::mark`) | Pass by address. Today `Marker::value` takes a `Value` by copy.                          |
| Host owners          | `HashMap<NonNull<u8>, u32>` keyed by cell address (`api_host.rs`)                    | Rehash moved keys.                                                                       |
| Shapes               | The prototype of a shape, and child edges keyed by prototype address (`shapes.rs`)   | Fix the field and rehash the moved edges.                                                |
| Atoms                | Open-addressing table of cell addresses (`atoms.rs`)                                 | Pin atom strings.                                                                        |
| Compiled code        | `Code::atoms` holds `Str` cells (`bytecode.rs`)                                      | Atoms are pinned, so no change.                                                          |
| `Map` and `Set`      | Object keys hash by their bits, so by address (`bi_collections.rs` `coll_hash`)      | Rehash each table with a moved key, or store an identity hash in the object.             |
| `WeakMap`, `WeakSet` | Hash by address (`weaktab.rs`)                                                       | Pin keys, or rehash.                                                                     |
| Feedback             | Inline cache entries                                                                 | Clear the feedback of the realm at evacuation.                                           |
| Collector state      | Owner heads keyed by address (`gc.rs`)                                               | Rebuilt per collection, so no change.                                                    |

- No conservative stack scan exists. The roots are exact. So evacuation is possible.
- A collection runs only at safe points of the interpreter (`interp.rs`) or from the host between tasks (`api_raw.rs`). Step 1 runs only in the second case. There, no Rust frame of a native function holds a cell.
- The largest work items: (1) the root walk must give slot addresses, not values; (2) `Map` and `Set` need an identity hash that does not depend on the address.
- To verify in the first build: the DOM side of `crates/bare` holds JS objects only through persistent slots and host owners. The code read did not find a struct field there with a raw cell pointer. This is not proven.

## 5. Where we land (idle PSS, MiB)

| After step             |   Run 2 |   Run 3 |
| ---------------------- | ------: | ------: |
| Today                  |   1,134 |   1,091 |
| 1. Evacuation          | 964–984 | 921–941 |
| 2. Dense cold spill    | 889–929 | 846–886 |
| 3. Cold parse facts    | 849–894 | 806–851 |
| 4. Flat code           | 704–774 | 661–731 |
| 5. Pointer compression | 619–704 | 576–661 |

All rows after "today" are hypotheses. Each step measures its real cut on 3 runs before the next step starts.

## 6. Options that were compared

| Option                                                | Why not chosen                                                                                                                            |
| ----------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| Tighter collection trigger                            | Idle PSS is flat (section 2.2); the gain is 0–25 MiB.                                                                                     |
| Sparse cold-block spill alone (#1190, #1191)          | Built: −61 MiB idle, +45 MiB peak. Kept as the store of step 2.                                                                           |
| Allocation by site and lifetime instead of evacuation | One site makes both short and long lived cells. A phase change that frees most of a heap still leaves sparse blocks. Kept as a later aid. |
| 4-byte cell header                                    | The header has 24 bits of flags today, and size classes step by 16 B. The gain is much less than 22 MiB.                                  |
| Code image shared across tabs or sessions             | `Code` holds `Str` cells of one realm. A disk unit needs a full verify (2026-11-22). Duplicate code across live realms is 0.3 MiB.        |
| Moving generational collector                         | At most ~23 MiB at idle (`design-gc-generations.md`).                                                                                     |

## 7. Risks

- **The evacuation pause.** It runs at idle, but a chat switch can come at any time. Section 4.1 gives the pause of a plain collection. Evacuation adds a copy and a fix-up pass.
- **A missed pointer.** A pointer that the audit missed gives a use after free. Miri and a debug mode that poisons old cells are the guard.
- **`Map` and `Set` identity.** An identity hash needs room in the object, or a side table.
- **Run spread.** Live JS was 275 MiB in run 2 and 367 MiB in run 3. Each step needs 3 runs.
- **Pointer compression CPU.** It is the largest step and the least measured.
