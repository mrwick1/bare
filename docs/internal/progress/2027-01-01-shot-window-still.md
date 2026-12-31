# shot-window-still: a shot does not wait for what moves outside its window

## Problem
A `shot` of tailwindcss.com took 2.4 s. Blood took 1.5 s. For 1.0 s after the last reply, Bare only waited. Scripts of the page move boxes below the window on each frame and never stop. `settle` in `crates/drive/src/run.rs` waited the whole `MOVING_GRACE` (1 s) for them. No pixel of the window changed in that second (62 looks, each one painted and compared).

## Design
The document changes after the first quiet look: `settle` paints the window and keeps a hash of the pixels. It paints again `IDLE_GRACE` (150 ms) later. The same pixels: the picture is ready. Other pixels: it compares once more, 150 ms later. A window that still moves gets the whole second, as before.
- A request, a picture or a font that comes in starts the wait again, as before.
- A picture of the whole page or of an element shows what is outside the window. It keeps the old rule.
- Two comparisons, not one: on tailwindcss.com a text caret shows once at the start in some runs.
- Rejected: compare every 150 ms until the second ends. A page that moves in the window then paints 7 times (+7% instructions on stripe.com).
- Rejected: look at the revision of the display list. It moves with each style change, also outside the window.

## Numbers
Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Base 68207c0d0. New process, no caches.

Wall time, median [min-max]:

| page | runs | before | after | Blood v0.1.14 |
|---|---|---|---|---|
| tailwindcss.com | 9 | 2.36 s [2.27-2.78] | 1.86 s [1.35-2.00] | 1.47 s [1.36-1.67] |
| stripe.com (moves in the window) | 9 | 4.77 s [4.62-5.41] | 4.68 s [4.59-4.83] | 1.62 s [1.55-3.63] |
| local: a box moves below the window | 3 | 1.05 s | 0.20 s | |
| local: a box moves in the window | 3 | 1.05 s | 1.05 s | |

The rest of the spread on tailwindcss.com is the reply time of its server (0.3 to 0.5 s for one request).

Instructions (3 runs for a local page, 5 for a live page):

| page | before | after |
|---|---|---|
| tailwindcss.com | 4,913-5,569 M | 4,392-4,971 M |
| stripe.com | 12,457-12,647 M | 12,991-13,042 M (+4%) |
| local: moves below the window | 67 M | 69 M |
| local: moves in the window | 67 M | 85 M |
| local: static page | 53 M | 53 M |

Cost: a page that always moves in its window is painted 3 times more. Peak memory of such a small page: 25-31 MB before, 33-35 MB after.

Pictures: 24 live sites with animations, first version of this change, and 12 of them again with the last version. Where two runs of the base give the same picture, base and new give the same picture, with one exception: tailwindcss.com can differ in 32 pixels. A code demo there starts to type later, and the old picture shows its caret (2x16 pixels). All the content is in both pictures.

Limit: an animation in the window that starts more than 150 ms after the page is quiet, while something moves below the window, is not in the picture. This is already so on a page where nothing else moves.

## Tests
`crates/drive/tests/shot_window_still_tests.rs` (5 tests): movement below the window is not waited for; an entrance of 600 ms in the window is done while something moves below it; a fetch is waited for; endless movement in the window gets the second; a picture of the whole page keeps the old rule. The other shot and settle tests of `bare-drive` pass (35 tests).

## Not tested
The cost rows (none of them takes a shot of a moving page), window mode, a full run of the `bare-drive` tests.
