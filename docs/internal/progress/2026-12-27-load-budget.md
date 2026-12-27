# A document gets its load wait once, not for each call (2026-12-27)

## Problem

An agent opens a page with a frame that never answers (or a blocking script that never ends). `open` ends at its time limit with `not ready: still loading`. After that, each call waits again:

| Call after the hung `open` (limit 1.5 s) | Before | After |
| --- | --- | --- |
| snapshot / find / click / type / read | 9.3 s each | 0.3 s each |
| eval | 9.0 s | 0 s |
| links | 4.0 s (frame ends at 60 s in this test) | 0.3 s |

A journey of 8 calls waited about 70 s for a page that needs 0 s.

## Cause

`snap::settle` (every snapshot, find, read, links, and the page card after an action) and `Session::eval` start with `Page::wait_load(10 s)`. The `load` event of the page waits for its frames, so a frame that never answers holds `load` for good. Each call then waits its own 10 s. `wait_load` ends about 1 s before its limit (it stops when the next look at the network would pass the limit), so a call takes 9 s.

The 10 s limit is for one document. It was never meant to be paid again by each call.

## Design

`Page::wait_load_call(limit)` is `wait_load` for the calls of an agent. The document gets `limit` of waiting in all, counted from the time it came in (`Session::document_age`, set where `used.documents` grows). The call waits `limit - age`. A document that is still on its way (`loading()`) gets all of `limit`, so a navigation is waited for as before. `eval` and `snap::settle` call it. `wait_load` and its other callers (`finish`, the waits after a navigation) do not change.

Complexity: one `Instant` for each session and one subtraction for each call. No new thread, no new wake.

Rejected: a flag "this document had its wait". It does not count the wait of `open`, so the first call after a hung `open` still waits 9 s. The age counts every wait of the document, also that of `open` and of other calls.

Rejected: a shorter limit for calls. The limit stays 10 s.

## What changes for the caller

- A load that ends inside the 10 s of the document is seen by each call, as before.
- A call that comes after the document is 10 s old does not wait for a load that is still open. Before, it waited up to 10 s more and saw a load that ended in that time. This is the only case where a call returns earlier than before.
- With `open timeout_ms` below 10 s, the first call waits the rest of the 10 s (8.5 s for 1.5 s). With the default timeout, no call waits.

## Measurements

Machine: this box (30 GB RAM, other builds running), loopback server (`~/.cache/10wh/fix/agent-waits/keep/srv.py`), `bare-mcp` release build with symbols, one session for each run. Base: `0401de7d4`. Wall time of each MCP call. Runs: 6 (3 for the hung page). Format: median (min to max).

Hung frame, open with the default limit (10 s), 3 runs:

| Call | Before | After |
| --- | --- | --- |
| open | 10003 | 10003 |
| snapshot | 9303 (9303 to 9307) | 302 (302 to 306) |
| find | 9314 | 309 |
| click | 9309 | 305 |
| type | 9307 | 304 |
| eval | 9002 | 0 (0 to 4) |
| read | 5001 | 302 |

First call is eval: eval 9002 before, 2 after. The later calls match the table above.

Hung frame, `open timeout_ms=1500`, 3 runs: first call snapshot 9305 before, 8303 after (the rest of the 10 s). Second and later calls: 9.3 s before, 0.3 s after.

Small page, every call in 11 states (idle, slow image, slow iframe, slow fetch, busy Worker, slow Worker, dropped connection, animation loop, interval, hung image, hung fetch; 6 runs): no call changed by more than noise. See the full table in the report of this branch. Slow server (200 ms for each request), idle, slow iframe and slow fetch: open 217 to 233 ms, snapshot 0 to 2 ms before and after.

CPU of an idle page (10 s, 3 runs): idle 0 ms, loop with `requestAnimationFrame` 150 ms, page with a hung frame 0 ms. Same before and after.

The wait stays 300 ms for each call while a frame loads (`settle` waits at most 300 ms for a child that loads). This is not changed here. It is the new floor of a call on a page with a stuck frame.

## Tests

- `crates/drive/tests/load_budget_tests.rs` (5 tests, about 10 s): the second read and the second eval after a stuck frame take under 1.5 s; the first call is held by the frame; an eval and a read that start before a frame that ends at 600 ms see its `load` handler; a loaded page does not wait. On the old code the two repeat tests fail (second call 10.0 s and 10.3 s) and the other three pass.
- `crates/drive/tests/load_budget_page_tests.rs` (4 tests): the limit is counted for the document and not for each call; the age counts from the arrival of the document; a frame that ends inside the limit ends the wait; a new document gets its own wait.

## Not tested

- A page in a window (`Host::Window`): it uses the same `Page` methods, but no window ran.
- The benchmark clock (`vclock`): `document_age` reads `vclock::instant`, as `wait_load` does. No benchmark ran.
- A hung main document or a hung blocking script (not a frame): same path, only the frame was measured.
- Other calls that wait for a stuck request: a screenshot of a page with a hung `fetch` waits 10 s and a screenshot with a hung image waits 5 s, before and after. Not changed.
