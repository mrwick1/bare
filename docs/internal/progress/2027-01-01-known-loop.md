# An action does not wait 300 ms for an animation loop that the driver knows

After each action, `snap::settle` waits until the page is quiet. A page with an animation frame loop that makes more than 8 changes of the DOM in a frame is never quiet, so each action waited the full 300 ms. The next action waited again.

Now the page remembers how many changes a frame of its loop makes (`Patience::frames`), from the first settle that waited the 300 ms. After a later action the settle waits for two frames. It goes on when the last frame made no more changes than that, plus the 8 that a quiet frame may make, and queued no timer, request or script. A loop that does more than before (it builds the answer to a click) still holds the settle for up to 300 ms. Timers that are due and requests hold the settle as before.

`bare-drive` has its own settle rule. It does not change.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Live pages, `bare-mcp`, a key press after the first action, wall time in ms, 3 visits each.

| Page | before | after |
|---|---|---|
| tailwindcss.com, press 1 | 334, 334, 334 | 50, 50, 50 |
| tailwindcss.com, press 2 | 315, 315, 315 | 32, 31, 31 |
| anthropic.com, press 2 | 300, 300, 299 | 82, 82, 33 |
| github.com, press 2 (only in visits where the loop runs) | 314, 315 | 40 |

The first action on such a page still waits 300 ms. kubernetes.io (a timer of 10 ms) and clerk.com (a request that always starts again) do not change.

## Checks

- `settle_known_loop_tests.rs`: an answer in the next frame is seen after two frames; a loop that builds 240 elements in six frames is waited for; a chain of short timers beside the loop is waited for. Without the two frames, two of the three tests fail. Without the limit on the changes, one fails.
- The tests of the settle rule (15 + 2) and of the screenshot wait (2 + 9) pass.

An effect that comes more than two frames after an action, through a loop that does no extra work until then, is now seen by the next read and not by this one. On a page with a quiet loop, or with no loop, this was always so.
