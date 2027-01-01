# A page runs its animation loop at 4 frames per second while its agent thinks

An agent calls the browser, then thinks for some seconds. The page went on at 60 frames per second in that time, and nobody looked. On docker.com
(particles on a canvas) that took 93% of a core.

Now a live page of `bare-mcp` rests 2 s after the end of the last call: a frame that only the animation loop asked for comes each 250 ms. The start
of the next call makes it due at once, and the page is at full speed during the call and for 2 s after it.

Not late: a frame that queued work (a task, a request, a script), a frame that an observer or a script outside the loop asked for, all timers, and a
page whose `load` has not fired. `document.hidden` stays false, and the time that a frame gets is the real time.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Base 1a5cfe4a0 and the merge base of this branch.
CPU ms in 4 s without a call, 3 spans of one visit:

| Page | before | after |
|---|---|---|
| docker.com | 3,662 to 3,709 | 378 to 417 |
| discord.com | 1,051 to 1,078 | 96 to 108 |
| cloudflare.com | 898 to 951 | 157 to 191 |
| tailwindcss.com | 391 to 427 | 49 to 50 |
| figma.com | 375 to 490 | 53 to 227 |
| gsap.com | 160 to 176 | 20 to 25 |

vercel, airbnb, reddit, sentry, nytimes, bbc, framer: no loop or a short one after the start, so no change.

The calls after such a span take the same time as before (screenshot 12 to 70 ms, press 31 to 316 ms on these pages). A page that rests still counts as
moving (`Page::moving_since`). Without that the screenshot of docker.com went from 61 to 650 ms.

11 cost rows (scheduler, observer, frames), glibc: mean +0.003%, none over the rule.

## Limits

- A loop that moves by a fixed step for each frame, not by the time, moves slower while nobody uses the page.
- A page in a window (`window=true`) and a step file of `bare-drive` do not change.
- Chrome goes further for a tab that is not visible: it stops the frames and slows the timers.
