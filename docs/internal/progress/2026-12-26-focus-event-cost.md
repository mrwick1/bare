# Cost of the event path on a page with no shadow root

Follow-up of PR #1449 (composed events across shadow roots). That change added a shadow host lookup to each step up the tree, also on pages with no shadow root.

## What changed

- `Document::parent_or_host` looks for a host only at a root, and only when the document has a shadow root.
- `retarget` and the `activeElement` getter return at once when the document has no shadow root.
- `browser_focus_tests::driver_focus_uses_the_event_engine_and_checkpoints` expected `stats().events > 0` at its end. A collect frees dead events, so the count is 0 there. The test failed before #1449 too when it ran alone. The line is gone. The log and the report checks of the same test still prove that the driver uses the event engine.

## Measurements

`focus_load`, profiling build, `valgrind --tool=callgrind`, archMachine, glibc allocator, one run for each cell (the count repeats within about 0.001%).

| Row | Before #1449 | After #1449 | With this fix | Against before |
|---|---|---|---|---|
| focus 1 | 53,853,288 | 54,118,041 | 53,880,102 | +0.05% |
| gc 1 | 48,725,219 | 49,063,582 | 48,696,978 | -0.06% |
| gc 10 | 440,085,282 | 443,797,697 | 440,128,353 | +0.01% |
| dispatch 1 | 40,465,027 | 40,426,699 | 40,417,661 | -0.12% |

## Not tested

- jemalloc, and the full cost matrix.
