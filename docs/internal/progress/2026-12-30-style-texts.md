# A text change no longer reads the `content` of every style

After each change of a page the browser asks: can the text of a `::before` or `::after` box change now, because it has a counter, a quote or `attr(x)`? To answer, it read the
`content` value of every different style, up to four times for each update. Each read took a lock and copied the text of the value.

The cascade now asks once, when it makes a style, and keeps the sum of the answers (`Styles::texts`). The question is one test of bits.

Another design: keep the answer for each picture set, by its number. It still needs a scan of the styles for each update.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base 8d750ade7. Instructions of the whole load, 3 runs.

| Page | before | after |
|---|---|---|
| 3,000 different styles, 200 text changes, one per frame | 2,026 M | 1,864 M |
| 300 different styles, the same | 278 M | 261 M |

stripe.com, 8 seconds: a profile of the build before has 22% of the instructions in these questions (`reads_text`, `reads_attrs` and what they call; samples with weights,
one run). They are not in the top of a profile after the change. The total of two visits is not comparable: the site serves different variants.

Cost rows against 8d750ade7 (`style_load`, `sheets_load`, 14 rows, glibc): mean change -0.007%, no row is over the rule. The largest growth is +0.053% (`style_load setget 10`).

## Checks

- `browser_text_reads_tests.rs`: a later change brings a style with `attr()` or a counter, then only the attribute or the counter changes. Chrome gives the same widths.
- 469 tests of `bare-css` and 151 tests of `bare` (generated text, counters, pseudo elements, geometry).
