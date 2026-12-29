# The list of the sheets stays when a change is not in a sheet

After each change of the page, the next read of a style or a size made the list of the sheets again (`Dom::plan`): a copy of the text of each `<style>`, a search for
`@import` in it, and a comparison with the sheets of the rules. edition.cnn.com has about 1 MB of CSS in the page and did this 310 times in a load.

Now the cache of the rules knows the sheet elements and their state (`Built::sheets`). When these are the same, the list is the same, and the read goes on. A page with
a sheet that is still loading, or with retained CSSOM inputs, makes the list as before. A page with shadow trees makes it again when a node that can hold a sheet moves.

`Document::sheet_revision` now also moves when the text of a `<style>` changes in place. The loader reads the same number. Before, it did not see such a change.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base 0869ca07a, 3 runs each, instructions.

| Case | before | after |
|---|---|---|
| edition.cnn.com, lists in one load | 950 to 965 M (310 to 315 lists) | 25 to 50 M (8 to 16 lists) |
| www.reddit.com, lists in one load | 222 to 239 M (28 to 29) | 49 to 66 M (5 to 7) |
| Local page, 1 MB of CSS, 5 style changes and size reads in each frame, whole run | 1,085 to 1,093 M | 303 M |
| The same page, an attribute that no rule reads | 205 to 216 M | 205 to 219 M |
| Small page | 79 to 83 M | 79 to 83 M |

Cost rows: 210 rows (computed styles, CSSOM, sheets, browser load, DOM, bare-stress), base bb6899bb7, glibc. Mean change -0.001%, no row over the rule.

## Checks

- In a test build, each read that keeps the list makes it too, and compares the two. 374 tests of `bare` about styles, sheets, CSSOM and shadow trees passed with it.
- `browser_sheet_list_tests.rs`: 14 ways to change a sheet, and a sheet that moves to another shadow tree at the same place.
