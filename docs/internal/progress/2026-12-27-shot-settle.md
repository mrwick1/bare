# shot-settle: a shot of an animated page ends after the grace

## Problem
`screenshot` (bare-mcp) and step `shot` of a page with a script that runs on every look (`requestAnimationFrame` loop, `setInterval(f,16)`, `setTimeout(f,0)` loop) took the whole step limit: 10,016 ms, with the note "not ready: scripts still running". A static page takes 10 ms.

## Cause
`settle` in `crates/drive/src/run.rs` ended only after two looks in a row with no task (`calm >= 2`). A script that runs on every look keeps `calm` at 0. Only the limit ended it.

## Design
`settle` starts a clock at the first look at which the page was quiet (document in, `load` ran, no request, no picture, no font pending, text not empty). A look that is not quiet resets it. The wait ends, with no note:
- `IDLE_GRACE` (150 ms) after the last change of the document (its revision and its text revision), or
- `MOVING_GRACE` (1 s) after the first quiet look, when scripts keep changing the page.

So a loop that changes nothing costs 150 ms, an entrance animation of up to 1 s is finished in the picture, and a counter that never stops costs 1 s. The "scripts still running" note is gone. The limit, the "body empty", "still loading" and "page stopped" notes, and the benchmark clock are unchanged.
- Not stricter than before: `calm >= 2` still ends the wait first. A static page ends at the same look as before.
- A page that builds its content with timers or rAF gets the same picture as `open` gives today: a page with content that is still loading, or with an empty body, is not quiet, so it is waited for. A page with a frame loop that shows a skeleton and replaces it more than 150 ms later is shot with the skeleton, as `open` does.
- Rejected: only the 150 ms rule of `open`. It cuts an entrance animation in the middle, and before this change the shot waited for its end.

## Numbers
Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs per cell (m.py, 3 shots each), bare-mcp, base 2b0c4784.

| case | before | after |
|---|---|---|
| static | 10-14 ms | 10 ms |
| setInterval 1 s | 26-28 ms | 25 ms |
| CSS animation | 26-28 ms | 25-26 ms |
| rAF loop that changes the page on each frame | 10,016 / 10,016 / 10,024 ms | 1,013 to 1,017 ms |
| rAF loop that changes nothing | the limit | 165 ms |
| `bare-drive` shot, 10,000 elements + rAF, 25% CPU quota, wall | 10,026 / 10,026 / 10,028 ms | 192 / 227 / 273 ms |
| same, CPU of the shot | 657-686 ms | 48-61 ms |
| same, peak RSS | 39.4-40.4 MB | 36.3-36.5 MB |

Pictures of the static, `setInterval`, and content (timer 100 ms) pages are byte-equal before and after. The CSS animation picture differs between two runs of the old binary too (animation time).

## Tests
New file `crates/drive/tests/shot_settle_tests.rs` (9 tests): rAF, 16 ms interval, 0 ms timeout loop end in under 2.5 s with no note; static page; a slow picture under rAF is waited for; a slow fetch under rAF is in the picture; content added after 500 ms is in the picture; a counter that never stops ends in under 2.5 s; an entrance animation of 600 ms is done in the picture. On the old code the three loop tests and the picture test fail. `shot_animation_loop.rs` changed: it now expects the quick end and no note. `shot_ready`, `settle_quiet_loop`, `settle_stopped` pass.

The two `bare-drive` rows with 10,000 elements are from the first version (150 ms for each loop).

## Not tested
Pages with real fonts under a rAF loop; window mode; the benchmark clock; the whole suite.
