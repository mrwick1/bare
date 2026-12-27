# A chain of messages with a frame or a Worker runs to its end

## Problem

A chain of `postMessage` hops between a page and an iframe or a Worker stopped in the middle. It went on only at the next timer of the page or the next tool call. With no timer, it stayed frozen. `open` returned while such a chain was at 30 to 179 of 400 hops. An `eval` that waited on a promise saw the same stop. Chrome never stops.

## Cause (proven)

`Page::tick` runs a turn only when `Page::work` says there is work. A turn ends after 8 ms (`sliced`). The last handler of that turn can leave a message in `Kids::outbox` (the message for a frame or a Worker). `Kids::live_work` did not look at the outbox. So `work` said "no work", and the next call came only from a timer or from a tool call.

Proof: a counter in `Kids::live_work` (temporary, not in the commit) printed the result and `outbox_len()` at each call, with `bare-mcp` on the old code.

| case | runs | what the trace showed |
| --- | --- | --- |
| iframe, 400 hops, `open` then idle | 5 of 6 stalled | each stalled run ends in 16 to 18 calls with `live_work=None outbox=1`; the run that finished ends with `outbox=0` |
| Worker, 1000 hops, `eval` on a promise | 12 of 12 stalled | about 150 calls (the 1.5 s of polls) with `live_work=None outbox=1` in each run |

Not the cause:

- A lost wake. The MCP worker clears its "wake queued" flag before it ticks, so a wake that comes after that queues a new job. The Worker thread parks with a token (`unpark` before `park` returns at once). `ThreadWorker::ready` already counts a Worker outbox that is not empty.
- A limit on hops per turn. Nothing stops a chain after a count; the slice is the only cut.
- A due task in a child. `Kids::next_due` already counts it in `next_scheduled_due`.

## Design

`Kids::live_work` returns `Some(true)` when `Kids::out_ready` is true: the outbox holds a message for a child that is not in the `Loading` state. A message for a Worker that still loads waits in the outbox until its page runs, so it is not work (else the loop would spin). Every other message is taken by the next `kids_turn` (delivered, or dropped for a frame that is gone or empty). So `out_ready` goes to false after that turn, and an idle page still sleeps. Cost: one borrow and a scan of an outbox that is empty in nearly all calls. A page with no children does not reach the code (`Browser::live_work_of` returns before `Kids::live_work`).

Rejected: a wake and a second `work()` look after each sleep. There is no lost wake, so it would not close the gap. Also rejected: a hop limit for each turn. It only slows a chain that has no stop.

Not changed: the settle rule of pages with no children, the virtual clock, the order of tasks, timers and messages.

## Measurements

Machine: archMachine (Ryzen 9 5900HX), quiet (`build-queue alone`). Binaries: `bare-mcp` of `36c58101` (before) and of this commit (after), same flags. Page and scripts: `~/.cache/10wh/fix/message-wake/`. Each cell is 6 runs (4 at `CPUQuota=25%`), wall time of an `eval` that waits on the chain, capped at 4 s. "stalled" is a run that did not finish in the cap.

| chain | parent timer | before: median (min to max) ms, stalled | after: median (min to max) ms, stalled |
| --- | --- | --- | --- |
| Worker 10 | none | 2 (2 to 4), 0/6 | 3 (2 to 4), 0/6 |
| Worker 50 | none | 5 (5 to 5), 0/6 | 5 (5 to 6), 0/6 |
| Worker 200 | none | 16 (15 to 16), 0/6 | 15 (15 to 15), 0/6 |
| Worker 1000 | none | 4010 (4010 to 4010), 6/6 | 68 (67 to 68), 0/6 |
| iframe 40 | none | 25 (25 to 26), 0/6 | 25 (25 to 25), 0/6 |
| iframe 80 | none | 28 (27 to 28), 0/6 | 28 (28 to 28), 0/6 |
| iframe 400 | none | 4030 (4029 to 4031), 6/6 | 50 (49 to 51), 0/6 |
| Worker 200 | 1000 ms | 15 (15 to 1008), 0/6 | 15 (15 to 16), 0/6 |
| Worker 1000 | 1000 ms | 3009 (2005 to 4010), 2/6 | 67 (67 to 68), 0/6 |
| iframe 400 | 1000 ms | 532 (50 to 2007), 0/6 | 49 (49 to 51), 0/6 |

The other cells with a 1000 ms timer (Worker 10 and 50, iframe 40 and 80) are the same before and after (2 to 28 ms).

`CPUQuota=25%` (4 runs): Worker 1000, no timer: 4010 ms and 4/4 stalled before, 217 ms (209 to 220) after. iframe 400, no timer: 4029 ms (3/4 stalled) before, 69 ms (56 to 97) after. Worker 200, no timer: 2/4 stalled before, 0/4 after. With a 1000 ms timer: Worker 1000 3024 ms before, 227 ms after; iframe 400 1018 ms before, 60 ms after.

`open` on a page that starts an iframe chain of 400 hops on load (6 runs): before, 4 of 6 runs left the chain at 92 to 331 hops, and it stayed there after 0.4 s of idle. After, 6 of 6 runs end at 400 hops when `open` returns (50 ms).

Idle page with one iframe and one Worker, 5 s, 3 runs: 0 ms CPU before and 0 ms after (10 ms resolution of `/proc`).

Endless ping-pong (the page sends to the frame or Worker after each reply, for ever), 5 s, 3 runs each:

| | before | after |
| --- | --- | --- |
| CPU of the process | 0 to 10 ms (0.0 to 0.2%): the chain stalls after 94 to 1817 hops | about 4,500 ms (88.6%) |
| hops in 5 s | 94 to 1817 | 68,000 to 71,000 |
| `eval` while it runs | 0 to 1 ms | median 0 to 1 ms, max 16 ms |
| `open` | 28 to 137 ms | 172 to 186 ms |
| a timer of 100 ms on the same page (3 s) | 30 ticks | 31 ticks |
| `eval` on a 500 ms timer promise | 509 ms | 513 ms |

So a page that sends messages for ever now uses one core, as it does in Chrome. Before, it stopped by chance. The cost is not paced. Pacing a chain that has no end needs a clock for the chain; it is not in this change (see below).

With PR #1499 (`perf/10wh-step-wake`) in the build, 6 runs each:

| | #1499 alone | #1499 and this fix |
| --- | --- | --- |
| Worker 1000, no timer | 4010 ms, 6/6 stalled | 68 ms, 0/6 |
| iframe 400, no timer | 31 ms, 1/6 stalled | 30 ms, 0/6 |
| Worker 1000, 1000 ms timer | 2016 ms (1054 to 3031) | 68 ms |
| `open` with the 400-hop chain | 3 of 6 stalled | 0 of 6 |

#1499 does not close the gap. The fix has no text conflict with it (`git apply` of the patch on its branch is clean), and it works with and without it.

## Tests

`crates/drive/tests/message_wake_tests.rs` (8 tests; the page is a loopback server, the loop is the loop of a window: `Page::tick`, then a sleep until the next time or a wake):

- a chain through a frame (400 hops), a Worker (1000), and both (400): 10 runs each, each run must end at its goal in 4 s;
- an `eval` that waits on a promise over a Worker chain of 1,000 hops: 5 runs;
- an endless ping-pong through a frame and through a Worker: `open` ends in 8 s (limit 3 s), and an `eval` answers in 500 ms;
- a frame removed at hop 50 and a Worker ended at hop 50: the count stays 50, then fewer than 10 ticks and under 50 ms CPU in 1 s;
- an idle page with a frame and a Worker: fewer than 10 ticks and under 1% CPU in 2 s.

On the old code, 4 fail (the three chains stopped at 34 to 446 hops; the `eval` ended with "the promise is still pending after 3000 ms"). The other 4 pass on both, as the brief asks for behavior tests. On the new code all 8 pass. Also run: `t` for `browser_child.rs` (the child test files, 4 files) and `browser_child_sibling_tests`, `browser_iframe_tests`, `browser_threaded_worker_tests`, `browser_worker_tests`, `browser_worker_run_tests`: all pass.

## Not tested

- The window (`Host::Window`) loop; only the MCP worker and the in-process loop.
- Nested frames deeper than one level, a message to a sibling frame, `MessageChannel` ports across frames, service workers.
- Cost gate rows (the change is in `live_work`, which a page with no child does not reach).
- Pacing of an endless chain (above). The decision is open: a chain that never ends uses about 89% of one core now.

## Noticed, not changed

- A Session without a wake hook polls every 4 ms; with a no-op hook (as in some tests) the first `eval` after `open` waited 1 to 2 s for a page whose child was still loading. It is the 1 s look of `Page::tick` while the hook is set.
