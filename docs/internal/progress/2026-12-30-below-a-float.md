# One float at the top of a page does not cost the rest of the page

The page of `Vec` in the Rust docs has one float near its top. The layout then did three kinds of work for everything below it that no answer needed.

## Design

- `avoid_floats` measured the content of each box that keeps floats out (`overflow: hidden`, flex, grid, table, `contain`), to know if it fits next to a float. Now it first asks if a float is at that height.
  For a box below all floats it stops at once.
- The last layout was not used again for any block after a float (`keep.rs`). Now a kept block is used again when no float is next to it. `Floats::mark` counts the floats and the questions about a place above
  the bottom of the lowest float. A block is kept when its layout does not move the mark. Before a kept block is used below floats, a walk over its fragments looks for a box that a negative margin moves up.
- `text-wrap: balance` works below a float. It was off after any float.
- `flex: 1 1 auto; min-width: 0` next to items of a fixed size is a common shell of a page. The item gets the room that is left, for each base size, so its content is not measured (`flex::measure`).

Another design: keep the content widths of each box for the next question. The first measure still costs one more pass over all text, and most of these questions need no answer.

## Numbers

Open the page and take a picture. Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs of each. Before: main d298b38da. Both sides were built on the Mac. M is a million instructions.

| Page | Before (M) | After (M) |
| --- | --- | --- |
| Rust docs `Vec`, local copy | 3,529 to 3,534 | 2,540 to 2,541 (-28%) |
| docs.python.org `os` | 1,911 to 1,914 | 1,546 to 1,547 (-19%) |
| Wikipedia, Rust | 3,243 to 3,677 | 3,093 to 3,107 (-10%) |
| docs.rs `tokio` | 925 to 976 | 822 to 946 (-13%) |
| theguardian.com | 6,657 to 8,124 | 6,587 to 6,819 |
| github.com, rust | 5,723 to 5,832 | 5,685 to 5,965 |
| news.ycombinator.com | 205 to 207 | 205 to 206 |
| stripe.com | 14,394 to 14,862 | 14,565 to 14,806 |

The percent is of the medians. The last four are the same within their spread. The pictures are the same, but for stripe.com (an animation) and a 18x16 pixel icon area of github.com, which also differs between two runs of other builds.

Cost rows (`layout`, `render`, `browser_load`, `scroll`, `frame`; 22 rows, 87fcf16df against this change): the mean is +0.039%, and no row is over the rule.

## Checks

- `flex_known_tests.rs`: the place and the width with `flex-basis: auto` and with five fixed bases, for four lengths of content. Cases where the content counts (two items that flex, factors below 1, `flex-wrap`).
- `keep_floats_tests.rs`: random changes to a page with floats, negative margins, `clear` and `shape-outside`. The kept layout must be equal to a full one. 420 seeds passed by hand, and 16 run in the test. Without the
  mark, or without the walk over the fragments, a test fails.
