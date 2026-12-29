# A frame that waits does not hold the page

2026-12-29

A page runs its frames in its own turns. A frame that needed a file from the network waited for it inside the turn. The scripts, timers and input of the page stopped, and so did all other frames. Ten frames waited one after the other.

A top page already works in another way: it stops before the file that is missing, and a later turn goes on. Now a frame of a live page does the same. The two flags that select this mode are set when the frame is made. `load` of the page still waits for its frames.

A frame that ran nothing in a turn now says that it waits. Without this, a frame with a slow `async` script kept the page busy: 1,316 M instructions for a wait of 1 s, and 16 M with it. `a_page_does_not_spin_while_its_frame_waits` tests this.

## Test pages

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Local server. Median of 5 runs. Before is main d2b94550a. The time is that of `open` and a `wait js` step, which checks every 100 ms after a while.

| Page | ms | M instructions |
| --- | ---: | ---: |
| app of the page, one frame with a script of 1 s | 1,106 → 103 | 12.7 → 14.8 |
| app of the page, one frame with a `fetch` of 1 s | 1,106 → 103 | 12.6 → 12.7 |
| app of the page, 10 frames with a script of 1 s | 10,123 → 104 | 43.9 → 59.0 |
| 10 frames with two quick scripts each, until all are done | 455 → 213 | 44.8 → 49.9 |
| one frame with a script of 1 s, until the frame is done | 1,106 → 1,006 | 12.5 → 16.1 |
| one frame with an `async` script of 1 s, until its `load` | 1,105 → 1,006 | 12.3 → 15.8 |
| no frame | 103 → 103 | 8.93 → 8.93 |

The spread of the instructions is below 2.5%. A page with a slow frame costs more instructions: it looks every 4 ms if a file is in, as a top page does.

## cnn.com

Five runs each, by turns, `open` and a screenshot: median 9.8 s (7.7 to 12.5) → 7.5 s (7.2 to 10.1). The time in which the page only waits: median 2.1 s → 0.7 s. The page changes from run to run.

## Not done

- The content of a frame is not drawn in a screenshot. That was so before.
- A worker still holds the page until its script is in.
- `import()` and the imports of a module still hold the page.
