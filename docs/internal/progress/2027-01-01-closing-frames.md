# A page that closes runs no frames

A page that closes gets `pagehide`, and Bare then runs it for up to 2 s until the requests of its handlers are done. In that time the page still had its rendering steps: animation frame callbacks, observers, motion, and the style and layout that they need. Nobody sees these frames. Chrome does not run them for a hidden page.

`frame_run` now returns at once after `Browser::hide`, and the scheduler asks for no new frame. Timers, promises and replies go on. The wait for the last requests did not change.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Base 0996593c3. Live pages, 5 runs each, instructions of the whole run.

| page | base | new | base runs | new runs |
| --- | --- | --- | --- | --- |
| github.com | 8,702 M | 8,037 M (-7.6%) | 8,485-9,029 | 7,709-8,321 |
| shopify.com | 7,242 M | 7,236 M | 7,207-7,299 | 7,137-7,292 |
| linear.app | 9,687 M | 9,669 M | 8,577-10,485 | 9,059-10,146 |
| notion.com | 9,371 M | 9,262 M | 9,146-9,902 | 9,100-9,387 |

GitHub waits about 1.6 s for two requests, with an animation on the page. The other three pages show no difference outside the spread. Wall time did not change. The pictures are the same on three pages; linear.app differs in one area, and it also differs between two runs of one build. The picture is taken before the page closes.

Cost rows of `animate_load`, `observer_load` and `scheduler_load`: 13 rows, all within 0.05% (glibc; the jemalloc side was skipped).

## Tests

`browser_closing_frames_tests.rs`: a page with a frame loop, a `ResizeObserver`, an animation and a timer. After `hide` the timer goes on and no frame runs. The old code fails this test.
