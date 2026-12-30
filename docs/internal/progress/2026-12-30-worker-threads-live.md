# A dedicated worker of a live page runs on its own thread

Microsoft Teams keeps its data layer in a dedicated worker. The worker ran on the page thread, so its scripts held the page. In a profile of a Teams load, the
work of child pages was 23% of the page thread (1 run).

## Design

- `Browser::threads_workers` picks the thread. A live page starts each dedicated worker with `ThreadWorker`, which only cross-origin isolated pages used before.
  A page on the virtual clock or the benchmark clock, and a page that is not live, keep their workers on the page thread, so replays stay exact.
- The page stays not isolated: `crossOriginIsolated` is false and there is no `SharedArrayBuffer`, in the page and in the worker.
- The page cannot look into a page on another thread. The worker gives it a `Level` (idle, an open event stream, waits for the network, runs). A page is not idle
  while a worker runs or waits for the network, as before.
- The worker sends its console records, listener errors and diagnostics to the page after each turn (`Note`). An isolated page lost them before this change.
- A port message that waits for a busy worker does not make the page turn (`PortHub::waits_for_threads`).
- A worker of a live page waits for no download in its turn, and it runs a turn only when it has work. The end of any download wakes each worker.
- The permissions of the page are shared with the worker thread, as the `indexedDB` stores and the caches are.

`terminate()` ends the thread after its current task. `EvalLimits::max_steps` bounds an endless loop.

## Numbers

Machine: arjun-e16 (16 cores), signed-in Teams at `teams.cloud.microsoft`, headless `bare-mcp`, `profiling` build, warm profile. Base `b998cc3c8`. 5 runs of each build, in
rotation. Medians, with the range.

| Teams | Before | After |
|---|---:|---:|
| Chat list shows | 11.1 s (10.1 to 11.7) | 8.1 s (7.4 to 8.5) |
| A chat is open | 12.8 s (11.5 to 13.4) | 10.5 s (9.3 to 12.1) |
| CPU time until the chat is open | 11.9 s | 12.4 s |
| PSS when the chat is open | 649 MB | 690 MB |

The same measurement on main `851fa94e8`, 5 runs of each build, in rotation:

| Teams on `851fa94e8` | Before | After |
|---|---:|---:|
| Chat list shows | 13.8 s (13.0 to 17.3) | 8.8 s (7.8 to 14.8) |
| A chat is open | 15.2 s (14.3 to 18.6) | 10.8 s (9.6 to 16.3) |
| CPU time until the chat is open | 11.7 s | 11.2 s |
| PSS when the chat is open | 616 MB | 626 MB |

One run of the new build took 14.8 s. The cause is not known. The network was slower than in the first set, so compare the two columns of one table only.

The total CPU does not fall: the work moves to a second core. Idle CPU after 45 s was 3.3% of a core after, and 1.5% and 3.8% before (1 run each, so no conclusion).

Two builds from the same base file, 5 runs each, gave 10.3 s and 10.5 s for the chat list. That is the noise of this method.

squoosh.app, excalidraw.com, vscode.dev, a MapLibre map, github.com and youtube.com opened with the same title and text length in both builds (1 run, YouTube 2 more). Only
the map had a worker at that time. vscode.dev shows an empty page in both builds.

- Cost rows (`cost_matrix.sh -g "session_load|scheduler_load messages"`, 6 rows, 3 runs each, glibc, against `b998cc3c8`): -0.025% to +0.016%. No row is over the rule, so the script skipped jemalloc. It ran as root because `perf_event_paranoid` is 4.

## Checks

- `browser_worker_thread_live_tests.rs`: 9 tests. A busy worker does not hold the page, 200 messages keep their order, the page is not isolated, console and listener errors arrive,
  the page is not idle while the worker runs and does not spin after, `terminate()` ends an endless loop, a deep recursion is an error, a worker of a worker answers.
- The tests of workers, frames, channels and the port hub pass (3 runs).
- `page_live_module_scripts_tests::a_bad_script_stops_no_other` fails in about half of the runs. It fails on the base too (10 of 20 runs). It has no worker.
- `page_live_module_once_tests::a_module_that_a_link_names_is_downloaded_once` failed 1 time in 6 runs of the group, and 0 times in 20 runs alone. Cause not known.

Not tested: Windows and macOS, a page with many busy workers, a Teams call, a session of hours.
