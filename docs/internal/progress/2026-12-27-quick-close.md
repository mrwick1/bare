# MCP `close` and a replacing `open` do not wait for `load` or for beacon replies

## Problem

`Session::finish` waits up to 5 s for `load` of the last page (`wait_load`), then `Page::hide` waits up to 2 s for the replies of the requests that the hide handlers start. MCP `close` and an `open` that replaces a session call it on the reply path. A page with a stuck third-party script made `close` take 4 s. A beacon with a reply in 1.5 s made it take 1.5 s.

## Cause

`Server::close` (`crates/mcp/src/main.rs`) called `Session::finish` before it replied. `Server::start` calls `close` first, so an `open` that replaces a session paid the same wait. Report: `~/.cache/10wh/hunt/w3-nav/REPORT.md`, section 1.

## Design

The page of a closed session ends in the background, on the worker thread that owns it. A page is not `Send`, so it cannot move to another thread.

- `Page::load_step` and `Page::hide_start`/`hide_waits` are the loop bodies of `wait_load` and `hide`, without the sleep. `wait_load` and `hide` use them: same behavior.
- `Session::close_later` gives a `Closing`. Its `tick` does the work of `finish` in small steps: wait for `load` (at most `END_LOAD_WAIT`), fire `pagehide`, wait for the requests of the handlers (at most 2 s). It never sleeps.
- The worker keeps the `Closing` values in `Server::dying` and ticks them with its live pages (`tick_live`). The worker ends when `live` and `dying` are both empty. A new `open` of the same name runs on the same worker, between two ticks.
- The first tick runs before the receipt. A page that is loaded fires `pagehide` before the receipt, as before.
- At most 2 pages close at once on a worker (`MAX_DYING`). The third makes the oldest end on the worker thread, as every close did before.
- The end of input (`Server` drop) hides the pages that still close, without the wait for `load`, and waits for their beacons (bound 2 s each). The server process still ends only after that. Before this change, a live page at exit was dropped with no `pagehide` at all.
- A `close` of a session on a disk profile keeps `finish`: it ends every page of the worker before the receipt. The caller may start another process on that profile next, and the OS lock must be free by then. Without this rule, a `bare-drive` that starts in the 7 s after the receipt finds the default profile locked and runs without the login.
- An `open` that replaces a session on a disk profile does not wait. The new session joins the open owner of the same profile (`Profile::open`), so it sees what the old page still writes. The page that closes keeps its claim on the profile (`ProfileUse`). So an `open` that puts a saved state in that profile is refused on another worker. On the same worker, it waits for the old page.
- Also not deferred: `close` with `report: true` (the full report needs the late logs and requests), a page in a window (its own thread), and a run with a tape or the virtual clock (a benchmark counts that work). These keep `finish`.

Rejected: moving the page to a thread of its own (not `Send`). Rejected: waiting for the bytes of a beacon instead of the reply (idea 3): the request goes through `Client::spawn` closures and two protocol writers (HTTP/1 and HTTP/2), and the page has no signal for "written". That is a change in the network crate, not a low-risk one. Not done.

## Not changed, and why

- `bare-drive` and MCP `run_steps` still wait at the end. The wait is the owner's choice of 2026-11-14 (`docs/decisions.md`, option A: the last document runs to `load`), and the report of these two is made after it: late logs, requests and cookies are in the report. A reply that skips the wait would drop them. A process that ends cannot defer anything. Options for the owner: a flag or an env variable that skips the wait for live runs with no profile.
- `close` with `report: true` waits as before.

## What changes for a caller

- The receipt of `close` counts cookies and the failure as of the call. A cookie set by a late reply is not counted. A page that is loaded and idle gives the same number as before.
- A page that is not loaded (hung script) fires `pagehide` after `load` or after 5 s, in the background. The page of the next session may start before that. A late write to the shared profile reaches it as it reaches any second session of that profile.
- A disk profile stays locked (OS lock) after a replacing `open` until the old page ends, at most 7 s, also when the new session uses another profile.
- The process end waits for the beacons of closed pages (up to 2 s each, in parallel).

## Measurements

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 5 runs per cell, median [min-max]. Baseline: `~/.cache/10wh/bin/bare-mcp` (2b0c4784). New: this branch, release build with symbols. Page and script: `~/.cache/10wh/fix/quick-close/` (`srv.py`, `m.py`, `c20.py`). `BARE_DATA_DIR` is an own folder. Loopback server.

`close`, memory profile:

| page | old | new |
|---|---|---|
| plain | 1 ms | 1 ms |
| stuck `<script src>` | 4002 ms [4001-4002] | 1 ms [1-3] |
| async script, reply in 3 s | 1002 ms [1001-1004] | 1 ms [1-30] |
| beacon, reply 60 ms | 67 ms [64-74] | 3 ms [1-4] |
| beacon, reply 1.5 s | 1505 ms [1504-1512] | 1 ms [1-1] |
| dropped connection | 2 ms | 1 ms |
| server down | 2 ms | 1 ms |

Replacing `open` of the same page (memory profile): stuck 4014 ms to 17 ms; async 3 s 1016 to 15 ms; beacon 1.5 s 1523 to 15 ms; plain 14 to 17 ms. Disk profile: stuck 4017 to 15 ms; async 3 s 1016 to 15 ms; beacon 1.5 s 1520 to 18 ms; plain 16 to 16 ms.

The old `close` of the async page took 1 s, not 3 s. Hypothesis: the `open` step already waited part of the 3 s. Not checked.

The final build, with the rule for disk profiles, 5 runs per cell, median:

| profile | page | `close` old | `close` new | replacing `open` old | replacing `open` new |
|---|---|---|---|---|---|
| memory | stuck script | 4006 ms | 0 ms | 4017 ms | 15 ms |
| memory | beacon 1.5 s | 1506 ms | 3 ms | 1519 ms | 23 ms |
| disk | stuck script | not run again | 4002 ms | 4017 ms (first run) | 15 ms |
| disk | beacon 1.5 s | not run again | 1506 ms | 1520 ms (first run) | 16 ms |

Process end after the last call (`exit`, stdin closed), final build: stuck 15 ms (old 15-32 ms), beacon 1.5 s 1518 ms (old 32 ms; the wait moved from `close` to the exit, and it does not grow).

20 sessions closed at once (memory profile, one MCP process):

| page | old: wall of the 20 closes, RSS, threads | new: wall, RSS, threads right after |
|---|---|---|
| beacon 200 ms | 814 ms, 32 MiB, 23 | 4 ms, 41 MiB, 43 |
| stuck script | 4005 ms, 28 MiB, 16 | 131 ms, 26 MiB, 37 |

The server got 20 of 20 beacons in both builds. HWM: 39 to 41 MiB (beacon page), 34 to 32 MiB (stuck page). The extra threads end when the pages end (the 4 s of a stuck page, 1 s of a beacon page).

## Tests

New file `crates/mcp/src/close_quick_tests.rs` (8 tests, all pass): receipt of `close` with a stuck script; receipt with a slow beacon and the beacon arrives; a replacing `open`; the beacon of a replaced page; end of input waits for the `pagehide` beacon of a page that is not loaded; a `pagehide` write to a disk profile is there for the next session (also in `local.bin` after the end); 20 closes at once with 20 beacons; the lock of a disk profile is free after the receipt, also when an earlier page of the profile never loaded. The timing tests need the new code. The other tests describe behavior that did not change; I checked it on the old binary with the script of the table, not with these tests (not run on the old code: it needs a second full build).

Also run: all `bare-mcp` tests after the merge with main `a640203e` (all pass), `bare-drive` tests `page_hide`, `replay`, `wait_load_limit` (all pass).

## Not tested

- Windows (headed) sessions: they keep `finish`.
- HTTPS, HTTP/2 and a slow TLS handshake for the beacon.
- A host (shared `bare-mcp --host`) with several clients.
- `bare-drive`, `run_steps`: not changed.
- Wall times are on a busy machine; the waits dominate.
