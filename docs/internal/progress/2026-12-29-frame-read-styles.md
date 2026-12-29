# A frame and the reads of a script each keep their styles

A page has two users of its styles: the frame that is drawn, and the reads of a script (`offsetWidth`, `getComputedStyle`). Each can update its
styles for a change. But each threw away the work of the other, and then styled the whole page again:

- An update of the frame dropped the styles of the reads when both held the same table.
- A new frame made a new cascade, also when the styles of the reads needed a small update only. After it, the reads had no log of changes, so
  the next read made a new cascade too.
- A change of a `<style>` or `<link>` element made a new cascade, also when the rules came out the same.

Now:

- The frame updates a copy of the table when a script reads styles too. A copy costs far less than a cascade. A page that only draws keeps one
  table, as before.
- A new frame updates the styles of the reads.
- The reads compare the rules before they style. When the rules are the same, only the change of the tree counts. A `<base>` still makes a new
  cascade.

One error is fixed too: `getComputedStyle(el, '::before')` read as an element with no rule while a frame held the styles.

## Numbers

Real sites, one load and one screenshot, 3 runs each. Machine: archMachine (Ryzen 9 5900HX), shared with other builds.

| Site | whole cascades before | after | instructions before | after |
|---|---|---|---|---|
| notion.com | 27, 24, 29 | 10, 11, 10 | 39.6, 36.2, 38.1 G | 33.0, 31.1, 32.7 G |
| cnn.com | 15, 26, 22 | 11, 10, 9 | 37.0, 44.0, 41.9 G | 36.0, 35.3, 34.2 G |
| theverge.com | 27, 29, 33 | 13, 14, 14 | 39.4, 52.7, 54.1 G | 36.6, 50.1, 50.3 G |
| nytimes.com | 35, 33, 38 | 18, 20, 21 | 94.9, 94.4, 99.5 G | 91.5, 86.1, 91.7 G |

The total of a site differs between runs, because the page changes. The number of cascades is the claim.

## Tests

`browser_computed_frame_tests.rs`: a frame and reads in both orders make no second cascade and give the styles of a new one; a page that only
draws keeps one table; a changed sheet still makes a new cascade; a `::before` reads right while a frame holds the styles.
