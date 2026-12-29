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
| github.com | 16, 15, 12 | 8, 9, 8 | 28.9, 28.3, 17.3 G | 27.2, 27.7, 26.4 G |
| stripe.com | 24, 21, 22 | 8, 8, 9 | 67.0, 27.5, 28.2 G | 29.3, 66.5, 29.5 G |
| amazon.com (6 runs) | 38 to 49 | 26 to 30 | 40.9 to 43.9 G | 40.8 to 42.6 G |

The total of a site differs between runs, because the page changes. The number of cascades is the claim.
A load of stripe.com takes about 28 G or about 67 G with both builds, by what the page does. Its cascade is cheap, so its total does not fall. One more
run of amazon.com after the change got an error page and is not in the table.

Pictures of 10 sites (the 7 above, react.dev, bbc.com, wikipedia.org) with both builds: 8 are equal in every pixel. stripe.com and amazon.com differ
less than two runs of the old build differ from each other.

Cost rows (`geometry_load`, `shadow_load`, `cssom_load`, `style_load`, `preload_load style`, 30 rows): all within 0.11% of main 888880c15. No row is
over the rule.

## Tests

`browser_computed_frame_tests.rs`: a frame and reads in both orders make no second cascade and give the styles of a new one; a page that only
draws keeps one table; a changed sheet still makes a new cascade; a `::before` reads right while a frame holds the styles.
