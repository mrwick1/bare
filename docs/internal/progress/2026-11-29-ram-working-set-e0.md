# 2026-11-29: working set of complex apps (E0) and the idle GC trigger

Measurement only. No code changed. This is step E0 of the RAM plan: before a design that keeps cold data out of RAM, measure how much of the RAM an app really touches.

## Method

- Machine: archMachine, AMD Ryzen 9 5900HX, 30 GiB RAM, Linux 7.2. glibc malloc.
- Binaries: release `bare-drive` of main 11550ab5; a profiling build (symbols) of main 8c09b352 for the GC probes. The two commits differ only in the service worker fix (#1174).
- Profile: a copy of a logged-in profile without `sw.bin`. Teams stores its service worker again on each run, so the file was removed before each run.
- Probe: write `1` to `/proc/PID/clear_refs`, wait, then sum `Referenced:` of `/proc/PID/smaps`. The result is the RAM that the process touched in the window. Mappings are split by kind: binary, malloc arenas, JS heap blocks (64 KiB aligned anonymous maps), other.
- Journeys (`bare-drive` steps):
  - Teams: open, wait for the chat list, open a chat, wait 85 s until RSS is flat ("settled"), clear, idle 120 s. Then clear and switch between 3 chats (about 25 s).
  - Outlook and WhatsApp: open, wait for the inbox or the chat list, settle, clear, idle 120 s.

## Working set

Share of RSS touched after the clear. Teams: 3 runs (t2, t3, t4). Outlook and WhatsApp: 1 clean run each.

| App      | Settled RSS   | Idle 10 s     | Idle 60 s     | Idle 120 s    | Active (3 chat switches) |
| -------- | ------------- | ------------- | ------------- | ------------- | ------------------------ |
| Teams    | 1010–1080 MiB | 25%, 25%, 25% | 33%, 31%, 31% | 36%, 34%, 34% | 76%, 75% (t3, t4)        |
| Outlook  | 404 MiB       | 6%            | 10%           | 11%           | not run                  |
| WhatsApp | 814 MiB       | 6%            | 39%           | 42%           | not run                  |

- Teams idle at 120 s: malloc 37% touched, JS heap blocks 37% touched.
- Teams active: JS heap blocks 98% touched, malloc 64%, RSS +120 MiB.
- Outlook idle: JS heap 9%, malloc 12%. CPU 0.5 s in 120 s.
- WhatsApp was not idle: the history sync still ran (RSS 825 → 903 MiB, 43 s CPU in 120 s). JS heap 87% touched. Its numbers are an upper bound.

Result: at idle, 64–89% of the RAM of Teams and Outlook is cold. During use, Teams touches almost all of its JS heap.

## Why the JS heap is touched: the collector

The collector of Vex (`crates/vex/src/gc.rs`) is a full, non-moving mark from all roots, with a lazy sweep. It has no young generation. Each collection marks every live cell.

Run g2 (profiling build, Teams, same journey) with uprobes on `Heap::start_mark` (fields `marked`, `grown`), `Heap::finish_mark` and `Heap::sweep`:

| Phase  | Length | Collections | Of the page heap (103 MiB live) | Time in those |
| ------ | ------ | ----------- | ------------------------------- | ------------- |
| Load   | 122 s  | 512         | 148                             | 9.1 s         |
| Idle   | 120 s  | 104         | 96                              | 5.9 s         |
| Active | 24 s   | 77          | 48                              | 4.1 s         |

- A collection of the page heap takes about 61 ms.
- At idle, the heap grew only 0.1 MiB (median, max 0.5 MiB) between two collections. The allocation trigger did not start them.
- The page heap holds 103 MiB live cells, but its blocks hold about 410 MiB resident (run r7). The heap is about 4 times its live size.

Run g4 (idle only, 150 s) put line probes on the three host calls of `collect`:

| Call site                                                              | Collections of the page heap |
| ---------------------------------------------------------------------- | ---------------------------- |
| `browser_loader.rs:1701`: collect when a turn settles with `tasks > 0` | 175                          |
| `browser_loader.rs:1943`: every 32 rounds or `collect_due`             | 0 (2 of small heaps)         |
| `browser_ui.rs:1410`: after a UI event                                 | 0                            |
| unknown                                                                | 1                            |

Result: at idle, any Teams timer makes a turn with a task, and that turn ends with a full collection of the page heap. This happens about every 0.8 s. So the idle collector alone marks the 103 MiB of live cells again and again, and cold objects never stay cold.

Hypothesis: the 98% touch during the active phase comes from more collections plus the lazy sweep and the allocation over all 410 MiB of blocks. Not measured apart.

## Memory cap test

Question: if the cold part of the RAM goes to disk, does Teams still work? Swap stands in for a disk image here.

Method:

- Run `bare-drive` in a cgroup with `systemd-run --user --scope -p MemoryHigh=250M -p MemorySwapMax=infinity`. The kernel then keeps about 250 MiB in RAM and pages the rest out to swap (64 GiB NVMe, swappiness 10).
- Journey: the Teams journey of the working-set test (21 steps).
- A sampler reads RSS, swap, major faults and CPU of the process every 1 s.
- `perf record -e major-faults -d` gives the code and the mapping of each major fault. Symbols come from `nm` of the profiling build.
- Two switches exist only in a local experiment build of main 91817ffc. They are not in main and are not for merge:
  - `BARE_X_NO_SETTLE_GC` skips the collect at `browser_loader.rs:1701`.
  - `BARE_X_FREEZE_MS=N` freezes the JS heap after N ms. All blocks leave the allocator, so new cells go to fresh blocks. `gc::collect` returns at once. Nothing is freed after the freeze.

Runs (1 run each):

| Run | Binary                                  | Settle collect | Heap freeze | Result     |
| --- | --------------------------------------- | -------------- | ----------- | ---------- |
| mh1 | release, main 11550ab5                  | on             | no          | fail, L17  |
| ns1 | release, experiment                     | off            | no          | 21/21 pass |
| pf1 | profiling 8c09b352, idle steps, perf    | on             | no          | idle only  |
| pf2 | profiling, experiment, GC line probes   | off            | no          | idle only  |
| pf3 | profiling, experiment, perf             | off            | no          | idle only  |
| fz1 | release, experiment                     | off            | at 180 s    | 21/21 pass |

Idle under the cap:

| Run | Major faults/s     | CPU (cores) | RSS         | Swap               |
| --- | ------------------ | ----------- | ----------- | ------------------ |
| mh1 | 7,964              | 0.34        | 178–232 MiB | 674 MiB            |
| ns1 | 8,342 (6,103 last 60 s) | 0.33 (0.27 last 60 s) | 169–226 MiB | 847 MiB |
| fz1 | 240 (last 60 s)    | 0.05        | about 210 MiB | +560 MiB from 180 to 240 s |

Step times under the cap (uncapped base: chat list 13 s, first chat click 0.8 s, chat steps 0.4–3.2 s):

- mh1: chat list 73 s, first chat click 10.8 s. The third chat did not show (L17).
- ns1: chat list 62 s, chat clicks 6.9 s, 27 s and 9.5 s.
- fz1: chat clicks 1.5 s, 4.8 s, 2.0 s and 0.9 s. Two chat views took 9.3 s and 6.8 s to show. Major faults during the 3 chat switches: 8,268/s.

Where the idle major faults come from:

| Run | Faults (140 s idle) | GC code | `Vm::exec` | libc  | JS heap blocks | malloc arenas | other anonymous |
| --- | ------------------- | ------- | ---------- | ----- | -------------- | ------------- | --------------- |
| pf1 | 211,603             | 65%     | 8%         | 20k   | 96k            | 67k           | 46k             |
| pf3 | 194,572             | 51%     | 13%        | 24.9k | 102k           | 60k           | 30k             |

- pf1, GC functions: `Heap::sweep` 31k, `Marker::drain` 25k, `Shapes::finish_marks` 21k, `Marker::cell` 20k, `Feedback::walk` 20k, `raw_collect` 12k, `Realm::collect` 8k.
- pf3, GC functions: `Heap::sweep` 30.3k, `Marker::drain` 18.6k, `Feedback::walk` 15.9k, `Marker::cell` 15.2k, `Shapes::finish_marks` 13.2k, `Realm::collect` 6.5k.
- pf2: without the settle collect, the page heap had only 4 collections in 140 s of idle. Each came after 80–101 MiB of growth, through a path without a probe (hypothesis: `alloc_in_task` in `roots.rs`). 40 collections of small heaps also ran.

Result:

- Under a cap, the idle cost comes from the collector, not from Teams. Without the settle collect, 4 full collections in 140 s still cause about half of the idle faults. The mark walks all live cells and all feedback. The lazy sweep and the allocation put new cells into free cells of cold blocks.
- When no collection runs and new cells go to fresh blocks (fz1), idle major faults drop 25 times (6,103 → 240 per second) and CPU drops 5 times (0.27 → 0.05 core). RSS stays at 210 MiB.
- fz1 does not free memory. A real design needs a collector that frees new garbage and does not walk old cells.
- Chat switches under the cap are still slow (up to 9.3 s). Pages come back one at a time. A wake prefetch of the pages that the last use touched is a hypothesis for this.

## Not tested

- The windowed browser. It uses the same turn path (`page.rs:1093` → `Session::resume`), but only `bare-drive` was measured. The polling of `expect js` in `bare-drive` may add turns.
- Outlook and WhatsApp active phases, and the collector counts for them.
- More than one run for g2 and g4.
- Chrome on the same journeys.
- More than one run of each memory cap case.
- A memory cap on the windowed browser, Outlook or WhatsApp.
- Reads from a real disk image instead of swap.

## Next

A design document in `docs/internal/` for keeping cold data out of RAM. These findings set its rules:

- A collection starts from real need and does not walk cold objects.
- New cells go to fresh blocks, not into free cells of old blocks.
- A collection does not walk all feedback.
- A wake after idle prefetches the pages that the last use touched.
