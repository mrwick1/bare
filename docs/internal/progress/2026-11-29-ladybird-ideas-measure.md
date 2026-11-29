# 2026-11-29: Ladybird and Chrome memory, and the Ladybird ideas measured

Owner requests (2026-11-28 and 2026-11-29): compare Vex with Ladybird's LibJS, measure Ladybird's memory against Bare and Chrome, then measure which Ladybird ideas pay off for Bare. This PR adds three design documents and this file. No product code changes.

## 1. Peak memory: Bare, Ladybird, Chrome

- Machine: archMachine (Ryzen 9 5900HX, 16 threads, 30 GiB). Live network.
- Builds: Bare `bd96a701` (release `bare-drive`); Ladybird main `0656dae1` (release, `--headless=text --temporary-profile`, which exits after the load); Chrome 155.0.8059.39 (`--headless=new --dump-dom`, a new profile for each run).
- Bare steps: `open`, then `expect js "document.readyState === 'complete'"`, then a read of the body text.
- Measure: the peak of the summed PSS of the whole process tree, sampled every 20 ms from `smaps_rollup`. PSS splits shared pages between processes, so a multi-process browser is not counted twice.
- Runs: 3 for each page and browser. Bare and Ladybird ran interleaved on 2026-11-28 (load average about 5). Chrome ran on 2026-11-29 on an idle machine. Peak memory depends little on load; wall time is not used.

| Page                          | Bare (MiB) | Ladybird (MiB) | Chrome (MiB) |
| ----------------------------- | ---------: | -------------: | -----------: |
| example.com                   |         14 |            323 |          390 |
| news.ycombinator.com          |         15 |            341 |          399 |
| en.wikipedia.org Rust article |         30 |            552 |          484 |
| developer.mozilla.org         |         22 |            383 |          426 |
| react.dev                     |         36 |            453 |          447 |
| docs.github.com               |         64 |            457 |          437 |
| docs.python.org tutorial      |         16 |            342 |          395 |
| doc.rust-lang.org book ch01   |         20 |            369 |          408 |
| nodejs.org                    |         32 |            360 |          443 |
| dev.to                        |         42 |            483 |          448 |
| Sum of the medians            |        291 |          4,063 |        4,277 |

- Spread (max - min): Bare up to 3 MiB on a page, Ladybird up to 48 MiB, Chrome up to 39 MiB.
- Ladybird runs 7 processes for each load. Medians of their peak PSS: `ladybird-render` 177.5 MiB (two processes: the page and a spare), `ladybird-gpu` 146.2 MiB (software bitmaps on this machine), `ladybird-probe` 94.1 MiB (only on some runs), `ladybird-hub` 34.2 MiB, `ladybird-net` 23.2 MiB.
- Chrome runs 15 processes. Medians: renderers 196.8 MiB, browser 168.0 MiB, zygote 68.3 MiB, utility 50.5 MiB, GPU 30.9 MiB.
- Page processes only: Ladybird 1,933 MiB summed, Chrome 1,949 MiB.
- Failures: 1 of 30 Ladybird runs (dev.to, run 1: "Unable to connect"). No Bare or Chrome failure.
- Not checked: whether the three browsers paint the same pixels. Bare's headless drive may paint less than the other two. Chrome's `--dump-dom` and Ladybird's text mode may stop at slightly different points after `load`.

## 2. The Ladybird ideas: what was measured

Source read: Ladybird `Libraries/LibJS` and `Libraries/LibGC` at `0656dae1`. LibJS is now mostly Rust (about 226,000 lines), with a bytecode interpreter written in a DSL (Flap), an optimizing SSA JIT, code flushing, off-thread compile, a parallel marker, an incremental sweep and block evacuation. Vex already has ropes, a style bloom filter, an idle collection trigger and shared style sheets.

- Machine: archMachine, shared with other agents (load average 2 to 5).
- Build: main `8c09b352` plus a probe (never shipped; a scratch worktree, `crates/vex/src/probe.rs` and hooks):
  - `BARE_LB_CPU=1`: thread CPU time (`CLOCK_THREAD_CPUTIME_ID`) inside `gc::collect`, `compile_unit` (load compile, code cache misses only), `Lazy::compile`, `JSON.parse` and `JSON.stringify`, and `ToPrimitive` of an object. Inclusive: script that they call counts.
  - `BARE_LB_MEM=1`: the time and the collection count at each frame entry of each code; the bytes of each compiled code at realm drop; after each collection, the block fill, the evacuable blocks (Ladybird's rule) and the free 4 KiB pages of non-empty blocks.
- Inputs: the 48 public journeys of `tools/drive/public`, live sites. Memory mode adds a 20 s idle step at the end (a timer keeps the page alive). curl-se and duckduckgo failed on every run of both modes and are not counted (46 journeys).
- Runs: 3 for each mode. Memory mode ran twice (the second time with the free-page count).
- Totals are the sum over the journeys of the median of each journey.

### 2.1 CPU

Share of the process CPU (sum of medians 12,274 ms).

| Work                         |    ms | Share | Share per run       |
| ---------------------------- | ----: | ----: | ------------------- |
| Collector                    |  66.6 | 0.54% | 0.44%, 0.63%, 0.53% |
| Load compile                 | 643.1 | 5.24% | 4.92%, 5.27%, 5.35% |
| Lazy compile                 | 518.1 | 4.22% | 3.99%, 4.18%, 3.89% |
| `JSON.parse` and `stringify` |  38.4 | 0.31% |                     |
| `ToPrimitive` of an object   |   0.8 | 0.01% |                     |

Largest load compile shares: nodejs.org 74.9 of 237 ms (32%), python docs search 28.7 of 129 ms (22%), docs.github.com 64.0 of 331 ms (19%).

### 2.2 Memory

| Item                                           | Set 1 (MiB) |              Set 2 (MiB) |
| ---------------------------------------------- | ----------: | -----------------------: |
| Compiled code at realm drop                    |       126.8 |                    142.0 |
| of which not entered for 15 s or more          |       110.9 |                    133.1 |
| of which not entered for 5 collections or more |        87.8 |                     80.1 |
| Vex heap mapped, at the peak collection        |       293.6 |                    293.9 |
| Live bytes in small cells                      |        82.0 |                     82.1 |
| Evacuable (Ladybird's rule)                    |        71.2 | 71.0 (runs 70.2 to 71.4) |
| Free 4 KiB pages in non-empty blocks           |             | 47.3 (runs 46.8 to 47.7) |
| Summed peak RSS (`wait4`)                      |     2,376.7 |                  2,372.7 |

The sites change between runs, so the two sets differ by up to 20% for code.

### 2.3 Decision against the bar (5 MiB or 2% CPU)

| Idea                                        | Result                                                                | Document                       |
| ------------------------------------------- | --------------------------------------------------------------------- | ------------------------------ |
| Code flushing                               | Passes: 80 to 133 MiB of cold code                                    | `design-code-flushing.md`      |
| Sparse blocks (evacuation or page release)  | Passes: 47 to 71 MiB                                                  | `design-heap-fragmentation.md` |
| Off-thread compile                          | Passes: 9.5% of CPU on the page thread (time to ready, not total CPU) | `design-offthread-compile.md`  |
| Parallel marking                            | Dropped: the collector is 0.54% of CPU                                |                                |
| A structural index pass for `JSON.parse`    | Dropped: 0.31%                                                        |                                |
| A per-shape cache of `toJSON` and `valueOf` | Dropped: 0.01%                                                        |                                |
| Optimizing JIT                              | Not measured; stays parked (`design-engine-rewrite.md` 6.12)          |                                |

## 3. Not tested

- Teams, WhatsApp and staging were not run, because another session works on the Teams login (owner hold, 2026-11-29). They are the main long-lived pages for flushing and fragmentation.
- Ready time was not measured, only CPU.
- The recompile rate of flushed code, the page faults of released pages and the share of pinned cells for evacuation are not measured. Each design lists them as its first step.
- test262 and the cost rows were not run: this PR changes no code.
