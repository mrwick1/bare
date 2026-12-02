# `-webkit-line-clamp` (2026-12-02)

Beta ticket OFS-52, part 2. Bare did not know `-webkit-line-clamp`, so a clamped paragraph showed all its lines. Builds on `2026-12-02-text-overflow-ellipsis.md`.

## What changed

- `-webkit-line-clamp: none | <integer >= 1>` is a picture property (`css/src/values.rs`). `getComputedStyle(el).webkitLineClamp` reads it.
- `display: -webkit-box` is read as `display: block`. Its computed value is `block`, not `-webkit-box` (a gap). `-webkit-box-orient` is dropped: the clamp assumes `vertical`.
- Layout (`layout/src/inline.rs`): `Breaker` counts the lines of a block that has a clamp. The height of the lines is the bottom of the Nth line. The lines after it stay in the fragment list, as in Chrome. `overflow: hidden` clips them.
- Paint (`paint/src/display.rs`): a clamped box with a text fragment below its content box ends its last visible text fragment with "…" (`clamped`, then `ellipsize` of part 1). The last visible fragment is the last whose middle is above the content bottom. The top of a fragment can lie above its line (line height under font height), so the top is no test.
- Not done: the unprefixed `line-clamp`.

## Tests

- `paint/tests/line_clamp.rs` (3): a 4-line paragraph at `-webkit-line-clamp: 2` is 40px high (2 lines of 20px) and has "…"; a clamp over the line count has no "…"; a border and a margin change nothing. The first one failed before the fix.
- `bare/src/browser_computed_line_clamp_tests.rs` (2).
- `bare-drive` on a local page (300x120, `font: 16px/20px sans-serif`, 150px box, border 1px): the box is 42px high and the second line reads "fox jumps over th…". The first version of the paint test passed while this check failed (the top-of-fragment test above). The tests do not cover that case.

## Cost rows

Machine: archMachine. Base: `f5aa05af` (main with part 1). 68 rows, 3 runs each (minimum), glibc: `bare-stress run` of `inline-*`, `text-*`, `boxes-deep-inline`, `floats-in-a-line`, `flex-nested-rows-text`, and `style_load`, `cssom_load`, `preload_load style`. No row is over +0.5%, so jemalloc did not run. Mean +0.056%. Highest: `inline-list` +0.30% (both sizes), `inline-block-in-inline` +0.28%, `inline-pre-lines` +0.26%. Most `text-*` rows: 0.000%.

Hypothesis: the rise in the `inline-*` rows is the two new `Breaker` fields and the check in `finish`. Not measured apart.

## Not tested

Windows. `-webkit-box` with children that are not text. A clamp on a box without `overflow: hidden`. A clamp where the last line has several styled runs (only the last run gets the "…"). The offstage tools (the check used `bare-drive` from this branch).
