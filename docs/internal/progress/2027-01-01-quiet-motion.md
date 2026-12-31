# A change that no rule reads does not stop the animations

After each change of a page, the next style read looks for new transitions and animations. For that look the page must show its own values. So the engine removed all animated values, styled the animated elements again, laid out the page, looked, and put the values back.

It did this for every change, also for an attribute that no rule reads. A script that writes a number on each element and then reads its style or box is common in agent work. On linear.app each such step styled 337 elements twice.

`motion_quiet` now reads the change log of the style engine before the look. When every change since the last look is an attribute that no rule reads, or a value of an animation itself, there is nothing to look at. The animations stay, at the time of now. `MotionState.moved` records what makes a look necessary: a cascade that saw another change, an animation event, or a script call on an animation. When a container changes its size, the cascade starts again with a full look.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Base 21ebc1aa9. A loaded page sets `data-ref` on each of the first 1,500 elements (all elements on vercel.com) and reads it after each write. 3 runs, in turns, in ms.

| page | read | base | new | median gain |
| --- | --- | --- | --- | --- |
| linear.app | style | 5,822-5,878 | 15-23 | 308x |
| linear.app | box | 6,597-6,701 | 18-19 | 349x |
| github.com | style | 604-612 | 36-37 | 16x |
| github.com | box | 765-779 | 30-30 | 26x |
| tailwindcss.com | style | 598-626 | 17-17 | 36x |
| tailwindcss.com | box | 760-807 | 24-25 | 33x |
| vercel.com | style | 91-93 | 7-7 | 13x |
| vercel.com | box | 91-94 | 6-7 | 15x |

A page load without such a script is not faster. tailwindcss.com: 4,527 -> 4,228 M instructions (median of 3 runs, no overlap). linear.app and github.com are within their spread. Wall time of the load, 13 runs in turns: linear.app 4.75 -> 4.78 s, github.com 3.18 -> 3.19 s (medians, no difference).

32 cost rows of `animate_load`, `cssom_load`, `observer_load`, `shadow_load` and `style_load`: largest change +0.119% (`animate_load together 1`), mean +0.005% (glibc; the jemalloc side was skipped).

## Checks

- `browser_motion_quiet_tests.rs`: 40 random pages with 40 changes each (classes, attributes, sheets, containers, `:has`, moves). The same page with the shortcut on and off gives the same styles and the same animation events at the same times.
- A script that numbers the elements makes no style work, with a virtual clock and with the real clock. The old code fails it.
- Pictures: github.com is the same. tailwindcss.com, wikipedia.org and theguardian.com differ from the base no more than the base differs from itself. linear.app moves by itself, so its pictures cannot show it.

## Known difference

In a longer random run (1,172 pages) one page differed. Both versions sent transition events there that a browser does not send (an ended transition starts again). The old code sent one more. This bug is older than this change.
