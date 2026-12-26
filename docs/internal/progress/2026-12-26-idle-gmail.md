# An idle Gmail page used one CPU core

Package I of [plan-best-of-both.md](../plan-best-of-both.md). Machine: AMD Ryzen 9 5900HX, shared with other jobs. Page: a signed-in inbox, no input. CPU is the process time from `/proc`.

## Causes

1. **A dead service worker started again in each turn.** The worker script of Gmail fails in Bare. The start event of that version stayed in the hub (`sw_hub.rs`), so each turn of each page of the origin started a worker for a version that was gone. One log shows 17,643 starts in one load. The page never slept. The busy state came only in some loads. Hypothesis: a race decides if the event is taken first.
2. **A child page collected its heap after each turn that ran a task.** The rule to skip this was only for the top page (`Run::resume`).
3. **Each turn copied the text of all style sheets** to ask if a sheet is missing (`feed_styles`), also when nothing had changed.

Causes 2 and 3 made each turn of cause 1 expensive.

## Changes

- `Hub::to_start` drops the events of a version that is gone. An open `fetch` for it goes to the network.
- A child page and a worker collect when the heap asks, as the top page does.
- `Run::feed_turn` skips the pass when the tree, the downloads, the viewport, the media features and the URL are the same and no download is open.

## Result

| Build | CPU of an idle page |
| --- | --- |
| Main at `ae67fe77` | 27 s in 30 s |
| Causes 2 and 3 fixed | 18.1 to 19.3 s in 20 s (3 parts of one run) |
| All fixed | 0.45 s in 60 s |

The busy state is random from load to load, so one quiet run proves little. Six more fresh loads used 1.48, 0.07 and 1.18 s in 10 s (10 s after the load) and 0.09, 0.27 and 0.19 s in 12 s (12 s after the load). None was busy.

## Tests

- `sw_hub_gone_tests.rs` (2), `page_child_collect_tests.rs` (1), `browser_loader_feed_tests.rs` (3). The two hub tests and the collect test failed before the change.
- `sheets_tests::a_failed_sheet_has_no_rules_but_is_counted_and_gets_an_error_event` used `zstd` as an unknown coding. Bare decodes zstd now, so the test uses `compress`.

## Not done

- Why the worker script of Gmail fails in Bare is not known. The inbox works without it.
- Two pages at the same time were not measured again. The cost rows did not run.
