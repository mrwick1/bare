# A changed sheet keeps the rules of the other sheets

Most scripts put a new `<style>` or `<link>` between the sheets of the page, not at the end. Then all sheets were parsed again and the whole page was
styled again. amazon.com does this about 20 times in one load with 1.2 MB of CSS, nytimes.com about 16 times and cnn.com about 5 times. A sheet that
left or got a new text did the same.

Now:

- The rules of the other sheets stay as they are. A new sheet goes at the end of the tables, and each rule has a number for its place in the page. This
  number settles a tie. The rules of a sheet that left stay in the tables, but no element finds them.
- The styles of the page stay. One walk over the page finds the elements that a rule of a changed sheet matches, and only these are styled again.
  This is also so for a sheet at the end.

The old way stays for a changed sheet with `@layer`, `@property` or `@font-feature-values`, for a page with style sheets in shadow trees, when more than half of the elements
match, and when more than half of the rules are of sheets that left.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs each. "Before" is the branch of `2026-12-29-frame-read-styles.md`.

A local page with 8 sheets (1 MB), 3,000 elements and a script that puts 20 sheets before the last one and reads a size after each:

| | before | after |
|---|---|---|
| instructions | 4.0, 4.0, 4.0 G | 1.0, 1.0, 1.0 G |
| whole cascades | 20 | 1 |

Real sites, one load and one screenshot:

| Site | whole cascades before | after | instructions before | after |
|---|---|---|---|---|
| cnn.com | 8, 10, 10 | 4, 4, 4 | 34.2, 35.5, 35.5 G | 29.3, 30.0, 31.5 G |
| theverge.com | 11, 16, 16 | 11, 13, 13 | 36.1, 50.6, 37.7 G | 37.5, 36.4, 36.5 G |
| notion.com | 10, 10, 10 | 9, 10, 9 | 35.1, 31.4, 32.9 G | 33.6, 30.1, 31.4 G |

amazon.com and nytimes.com are not measured: both began to answer with a page for robots after the runs of this day.

Again on main 6dcf26542, which has the parent keys too: cnn.com 34.1, 33.9, 33.7 G before and 30.4, 29.5, 29.6 G after (whole cascades 9, 9, 9 and 4, 4, 4); the local
page 4.0 and 1.0 G. notion.com (29.3, 28.0, 29.6 and 29.3, 28.9, 28.6 G) and theverge.com show no clear change. Peak memory of the local page 56 and
50 MiB, of cnn.com 179 to 254 and 236 to 247 MiB.

Cost rows (`geometry_load`, `shadow_load`, `cssom_load`, `style_load`, `preload_load style` and `bare-stress`, 210 rows): the largest growth is 0.23%
(`boxes-list-items 200000`). No row is over the rule.

## Tests

`browser_computed_sheet_tests.rs`: sheets that come, go and change between other sheets give the right styles with no second cascade; a rule that leaves
together with the class that it read; a linked sheet that arrives with no change of the tree; the order of `@keyframes` and `@font-face`; 60 rounds of 12 random edits
(sheets, classes, elements) against a new page with the same document. One run of 1,500 rounds with another seed passed too.
