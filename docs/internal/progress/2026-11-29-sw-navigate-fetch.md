# 2026-11-29: a worker `fetch` in a navigation reply

## Bug

A profile with the Teams service worker could not open `https://teams.microsoft.com/v2/`. The load failed with "network error".
Teams redirects to `https://teams.cloud.microsoft/?...`. That URL is in the scope of the stored worker. The worker answers the
navigation with `fetch(...)` (cache miss path).

## Cause

The `fetch` event of a navigation is the first event of a worker that starts for it. `dispatch_events` ran it in the first turn of
the worker page, before `run_page`. `run_page` is the call that sets the fetch origin (`configure_fetch`). So `fetch()` in the worker
threw `NotSupportedError: fetch without a configured document origin`. `respondWith` rejected and the reply was `FetchReply::Error`.
Evidence: a probe in the `fetchReply` op printed that error with the stack in `tS`, the Teams cache-miss function.

## Change

`Browser::dispatch_events` (`browser_sw.rs`) returns at once while the page has no fetch origin. The events stay in the hub. The
next turn (after `run_page`) dispatches them. The proper place is the worker start in `browser_child.rs` (`child_browser`), which is
out of the scope of this task. Hypothesis: a `configure_fetch` there would also be right.

## Tests

`crates/bare/src/browser_sw_fetchnav_tests.rs` (new, 1 test): a worker answers a navigation with `fetch('/data')`. Before: the load
fails with "network error". After: the document of `/data` loads. `t` passes (7 tests) and `cargo check -p bare` passes.

## Live

Profile copy with `sw.bin`, `https://teams.microsoft.com/v2/`, `bare-drive`, archMachine. Before: `L3 FAIL ... network error`.
After: `L3 ok` (18.8 s). One run after the fix.

## Cost rows

`tools/js/cost_matrix.sh -g 'browser_load|session_load|navigation_load|loader_load'`, base = HEAD `46e59366` against this branch,
archMachine, glibc. 42 rows, none over +0.5%. Mean change -0.015%.

## Not tested

Other worker events that need a fetch origin (a `message` handler that calls `fetch`) were not run. They now wait one turn.
