# A page that is always busy gives its child frames a turn

A child frame (an iframe) ran only when its page had no task to do. On docker.com each animation frame takes longer than 16 ms, so the next one is always due. The frame of its captcha never ran, and the `load` event waits for that frame. Each `open` waited 10 s and then said "not ready: still loading", and each screenshot waited 10 s too.

Now the child frames get a turn when they waited 50 ms (`KIDS_EVERY`), also when the page has a task. A page that is not busy does not change: its frames ran already each time that it had nothing to do.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. docker.com, `bare-mcp`, wall time in ms, 3 visits each.

| Call | before | after |
|---|---|---|
| open | 10,030 to 10,052 | 2,062 to 2,639 |
| first screenshot | 10,099 to 10,112 | 1,167 to 2,216 |
| second screenshot | 10,065 | 1,064 to 1,096 |

49 cost rows (loader, session, scheduler, resources, navigation, platform, text), glibc, measured with the four changes of this day together (busy page frames, moving screenshot, typed arrays, fonts): mean +0.028%, largest +0.441% (`scheduler_load timers 10`), none over the rule.

## Checks

- `busy_page_frame_tests.rs`: a page with back-to-back 40 ms animation frames and a child frame that sends a message. Without the fix it fails: the `load` event does not come in 8 s.
- The tests of `bare` with `child`, `frame`, `worker`, `loader`, `popup`, `storage` or `session` in the name: 508 pass. One fails, and it fails on main too (`a_fatal_error_in_the_same_task_wins_over_a_navigation_and_nothing_loads_after_it`).
