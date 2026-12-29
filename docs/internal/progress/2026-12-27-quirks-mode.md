# Quirks mode

2026-12-27. Branch `fix/quirks-mode`, base `0e8d3d02b`.

## What changed

Bare laid out each page in standards mode. A page with no doctype, or with an old one, gets quirks mode or limited quirks mode in Chrome.

- **The mode.** The parser reads the name, the public id and the system id of the doctype (`crates/html/src/doctype.rs`, the lists of the HTML Standard). `document.compatMode` gives the result.
- **Lines.** In both modes a line has no strut: only what is on a line gives it a height. A list item keeps its strut, as in Chrome.
- **Margins.** In quirks mode the first and the last default margin in a cell or in the body goes away (`Hints`).
- **Tables.** In quirks mode a `<table>` stays in an open `<p>`.

## Pixels

Two lab pages compare the rules with Chrome 159. `qk2`: 83 pixels differ. `qk`: 2,797 differ, most of them in a case of margins (see Gaps). The login link of news.ycombinator.com is now at its place.

## Cost

Instructions, glibc and jemalloc, 118 rows of layout, tables, text and styles.

- A page with a doctype: mean −0.5% under glibc. No row is over the rule under both allocators.
- A page in quirks mode: 53 of the 118 rows are over the rule, by +0.8% to +4.7%. The highest are `inline-many-spans` (+4.7%), `table-fixed-layout` (+4.2%), `inline-block-in-inline` (+4.2%) and `boxes-spaces-between` (+3.7%). Reason: the breaker asks for the height of the box of each text. Quirks pages are few, so this is a known cost.
- The pages of `bare-stress` had no doctype, so they now have one: the rows measure the usual mode. The numbers above for both modes come from the same rows with and without it.

The unit tests of layout also had no doctype. Their numbers are those of standards mode, so the test helper adds one.

## Gaps

- The margin of a `<p>` in a `<div>` in a cell does not collapse as in Chrome.
- An `<input>` in quirks mode has `box-sizing: content-box`. Chrome has `border-box`.

Not tested: wall time, Windows.
