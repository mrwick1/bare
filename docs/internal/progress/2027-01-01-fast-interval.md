# An action does not wait 300 ms for a fast interval that does nothing

The settle rule skips an interval that changes nothing, if its delay is 16 ms or more. A faster interval was always taken for work in progress. kubernetes.io has one of 10 ms that checks the place of its footer, so each action there waited the full 300 ms.

Now a `setInterval` of 4 to 15 ms is a poll too when its runs changed nothing for 300 ms. A run that changes the DOM takes back 50 ms of that, so the settle waits for the next 5 quiet runs or so. After an action of the driver the settle waits for the next run of the interval, because that run may answer the action. A delay under 4 ms and a `setTimeout` that arms itself again stay work.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. kubernetes.io, `bare-mcp`, wall time in ms, 3 visits each.

| Call | before | after |
|---|---|---|
| key press after the first screenshot | 303 to 327 | 6 to 25 |
| scroll (the interval answers it) | 304 to 312 | 8 to 126 |
| key press after it | 305 to 311 | 22 to 81 |
| second scroll | 303 to 307 | 7 to 10 |
| key press after it | 306 to 309 | 10 to 68 |

11 cost rows (scheduler, session, handler), glibc: mean +0.060%, largest +0.351% (`scheduler_load timers 10`), none over the rule.

## Checks

- `settle_fast_interval_tests.rs` (bare-drive): an action does not wait for the idle interval, and the four letters that the interval types after a click are all there. The first fails without the rule, the second without the look at the next run.
- `browser_settle_tests.rs`: an interval of 2 ms, a `setTimeout` of 5 ms that arms itself, and an interval of 5 ms that changes the page each time never settle. An interval of 5 ms that does nothing settles. Before, the test used that last one as a page that never settles.
- The tests of `bare` with `idle`, `scheduler`, `timer`, `session` or `interval` in the name: 200 pass. One fails, and it fails on main too.
