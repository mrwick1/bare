# One sample of the animations for each 16 ms on the live clock

PR #1679 let `motion_sample` run again each time that the time of the animations moved. A frame moves that time, so a script that read the layout
and the frame after it sampled the animations twice. Each sample restyles the animated elements. Now a sample holds for 16 ms on the live clock too,
as before #1679. The end of an animation and a change by a script still force a new one.

## Numbers

Signed-in Teams on arjun-e16, headless, 20 keys in the compose box, median time from the key to the task after the next frame:

| Build | Runs | Range of the medians |
|---|---:|---:|
| `94a180ca3`, before #1679 | 3 | 24.7 to 27.4 ms |
| `e048209e2`, #1679 | 2 | 34.9 to 36.4 ms |
| `d18681c79`, main | 8 | 33.0 to 39.6 ms |
| This change on `60f327af4` | 4 | 26.3 to 27.3 ms |

`a_frame_soon_after_a_read_keeps_the_sample` fails without the change. The 57 motion and web animation tests pass.

## Not solved

A click on Calendar shows the view after more than 600 ms in 10% of the clicks before #1679 (20 clicks), in 44% with it (16) and in 71% with this
change (24). The sum of the long tasks is about the same. Hypothesis: a task of about 0.8 s runs before the view changes instead of after it.

Not tested: the full test suite, WPT, a real window.
