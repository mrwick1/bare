# A screenshot of a page that always moves waits one time

A screenshot waits until what the window shows stands still, for at most 1 s. On a page that always moves (a carousel, a canvas, a video-like animation) each screenshot waited the full 1 s, also when the movement was minutes old.

Now the page remembers when the movement began (`Patience::moving`). The 1 s counts from that time and not from the screenshot. A page that stood still for 150 ms starts again. An action or a script of the driver starts the wait again too: what it began to move has its time to end.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Live pages, `bare-mcp`, wall time in ms, 3 visits each.

| Page | Screenshot | before | after |
|---|---|---|---|
| gsap.com | second, 4 s after the first | 1,013 to 1,030 | 7 to 8 |
| gsap.com | 4 s after a scroll | 1,019 to 1,027 | 7 to 8 |
| discord.com | second | 1,025 to 1,033 | 12 to 16 |
| discord.com | 4 s after a scroll | 225 to 235 | 56 to 65 |
| figma.com | second | 1,029 to 1,036 | 28 |
| figma.com | 4 s after a scroll | 1,010 to 1,020 | 21 to 23, and 1,415 in one visit (a late picture) |

The CPU of the second screenshot falls too: discord.com 330 to 348 ms before, 11 to 16 after. The first screenshot of a page and one right after an action wait as before.

49 cost rows (loader, session, scheduler, resources, navigation, platform, text), glibc, measured with the four changes of this day together (busy page frames, moving screenshot, typed arrays, fonts): mean +0.028%, largest +0.441% (`scheduler_load timers 10`), none over the rule.

## Checks

- `shot_moving_tests.rs`: a page that always moves is waited for one time, and the screenshot after an action shows the end of its movement. Without the change the first test fails. Without the new start at an action the second test fails.
- The test of a full-page screenshot in `shot_window_still_tests.rs` measured the 1 s from the screenshot. It now measures from the start of the page.
- The other tests of the screenshot wait and of the settle rule pass.

A page that moves all the time and starts a new movement by itself, without an action, is not waited for again: the screenshot shows it as it is.
