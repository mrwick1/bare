# The content of a table cell with its own height

2026-12-27. Branch `fix/cell-align`, base `2b8ec5738`.

## What changed

A cell with a `height` smaller than its row put its content at the wrong place. Bare centered the `height` of the cell. Chrome centers what the content needs. In a row of 64 px, the text of a cell with `height: 30px` was 5 px too high, and with `vertical-align: bottom` and `height: 40px` it was 20 px too high.

`table.rs` now keeps the height that the content needs (`Laid::natural`) and uses it for `middle` and `bottom`.

## Pixels

The lab page has 14 cells with `middle`, `bottom`, `top` and `baseline`, a cell over two rows and `box-sizing`. All agree with Chrome 159 now, but for the gap below. Eight public pages (Hacker News, kernel.org, debian.org, postgresql.org, danluu.com, lobste.rs, docs.python.org, w3.org) are as before. The test `cell_heights.rs` failed before the change.

## Cost

18 `table` rows of `cost_matrix.sh`, against `dd3c87c0b`, instruction counts on archMachine: the mean is +0.164% with glibc. No row is over the rule.

## Gaps

- A child with a height in percent does not get a part of the final height of its cell.

Not tested: wall time, Windows.
