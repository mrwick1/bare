# The first read of a page starts from the styles of its frame

A window frame makes the styles of the page and then updates them in place. The first script that read a size or a style after that made them again from nothing, although the frame had them. The reads kept no table until then, to save memory.

## Design

The frame and the reads share one table until the first read. `Dom::restyle_frame` updates it in place, with no copy, and gives it back to the reads with its new key. The damage log of the reads starts again there. The first read then restyles only what changed since the last frame.
From the first read on, each has its own table, as before.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Before: 2c5efcbd5, the branch that main 2061dcb7f merged with no other change. Both sides were built on the Mac. Load and picture, 3 runs each. M is a million instructions.

| Whole-page style passes in one load | Before | After |
| --- | --- | --- |
| Tailwind | 2, 802 to 804 M | 1, 427 to 428 M |
| Vercel | 4, 551 M | 3, 416 to 433 M |

MDN and GitHub do the same work as before. Peak memory does not move (5 runs each on Tailwind, Vercel, BBC, Wikipedia, docs.python and GitHub).

56 cost rows (`browser_load`, `style_load`, `animate_load`, `geometry_load`, `observer_load`, `scroll_load`, `shadow_load`, `cssom_load`): none is over the rule, mean -0.005%.

## Checks

- `browser_first_read_tests.rs`: 60 random pages with edits and frames, then the first read: it equals the read of a page with a new cascade. The number of whole-page style passes does not grow.
- `a_page_that_only_draws_keeps_one_cascade` now checks that the frame and the reads hold the same table.
