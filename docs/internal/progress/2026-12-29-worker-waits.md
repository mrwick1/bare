# A worker that waits does not hold the page

A page runs its Web Workers in its own turns. A worker that needed a file waited for it inside the turn: its script, and each `fetch` that it made. The
scripts, timers and input of the page stopped for that time, and so did all other workers. Eight workers waited one after the other.

A frame of a live page stops waiting in this way since `2026-12-29-frame-waits.md`. Now a worker does the same: its turn ends, and a later turn goes on when the file is here.

A message that the page posts before the script of the worker ran must not get lost, because the worker has no listener yet. It stays in the outbox of the page
until the script ran. When the script does not load, the worker object gets its `error` event, as before.

A service worker still waits in its turn. So does `importScripts`, which is synchronous by the standard, and the imports of a module worker.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. A local server waits 500 ms before the slow reply. 3 runs each. Base: main 09491fe92.
"Timer" is when a `setTimeout` of 50 ms of the page ran.

| Page | all workers answered | timer | Chrome: answered, timer |
|---|---|---|---|
| 1 worker with a slow script | 503, 502, 502 → 507, 503, 503 ms | 503, 502, 502 → 50, 50, 50 ms | 555, 555, 557 ms, 50 ms |
| 1 worker with a slow `fetch` | 503, 503, 503 → 504, 504, 504 ms | 503, 503, 502 → 50, 50, 50 ms | - |
| 8 workers with a slow script | 4,013, 4,014, 4,014 → 1,011, 1,017, 1,016 ms | 4,013, 4,014, 4,013 → 50, 50, 50 ms | 1,057, 1,056, 1,056 ms, 50 ms |
| 8 workers with a slow `fetch` | 4,017, 4,016, 4,017 → 1,018, 1,018, 1,019 ms | 4,017, 4,016, 4,017 → 50, 50, 50 ms | 4,051, 4,045, 4,047 ms, 50 ms |
| 1 quick worker | 2, 2, 2 → 3, 3, 3 ms | - | 53, 25, 54 ms |

The server is HTTP/1.1, so 6 requests run at a time: 8 take two rounds. (Chrome asks for the same URL one after the other, to use its cache.)

A page with nothing to do and a worker whose script takes 2 s: 14.0 → 22.0 M instructions of the user part, 1 run each. The page looks every few milliseconds if the file is here, as
it does for its own files. With 100 ms: 13.9 → 14.3 M. A page with no worker: 12.6 → 12.6 M.

A screenshot waits for the worker as before (1.67 s with a script of 1.5 s, both builds).

Ten real sites (one load each: notion.com, excalidraw.com, github.com, tldraw.com, squoosh.app, openstreetmap.org, maplibre.org, codesandbox.io, play.rust-lang.org, regex101.com) are equal in every
pixel, and show no clear change in time. Not checked: how many of them start a worker on the first page.

## Tests

`page_live_worker_wait_tests.rs`: 7 tests. The server holds the slow file until the page asks for another one from a timer, so a worker that holds the page fails the test. They check the script (classic
and module), the messages and ports that were sent too early, a slow `fetch`, two workers, a script that does not load, `terminate()` while it waits, and that the page does not spin. 452 tests of the workers,
service workers, frames, messages and live pages passed.
