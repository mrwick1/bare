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

## Not tested

- The windowed browser. It uses the same turn path (`page.rs:1093` → `Session::resume`), but only `bare-drive` was measured. The polling of `expect js` in `bare-drive` may add turns.
- Outlook and WhatsApp active phases, and the collector counts for them.
- More than one run for g2 and g4.
- Chrome on the same journeys.

## Next

A design document in `docs/internal/` for keeping cold data out of RAM. These findings set its first rule: a collection must start from real need and must not walk cold objects.
