# `insertRow(-1)` and `insertRow(0)` find the row without the list

Part of the DOM growth hunt (`~/.cache/10wh/hunt/w2-dom/REPORT.md`, section 3). Base: `2b0c4784`.

## Problem

`table.insertRow(-1)` costs O(rows) per call. 10,000 calls: 4,994 M instructions. Chrome takes 10 ms.

## Cause

`insert_row` built the whole list of rows (`ids`, `table_rows`, `kids`, a string compare per child) to use its last or first member.

## Design

`edge` in `browser_table.rs` finds the first or the last member of a list without the list. A table puts the rows of `thead` first and the rows of
`tfoot` last, wherever the sections are, so `edge` looks at the groups in that order and stops at the first row: from the front
`thead`, direct `tr` and `tbody`, `tfoot`; from the back the other way. It walks the children of the table from the end that it needs. A table
with a few sections costs a few steps. A flat table with no `tfoot` still reads its children once per call, which is the same walk as before, without
the list. `charge` counts the steps of the walk.

The same helper covers `deleteRow(-1/0)`, `section.insertRow(-1/0)`, `section.deleteRow(-1/0)`, `insertCell` and `deleteCell`. Index -1 of an insert
needs no search at all. Any other index builds the list as before. The errors are the same, with the same text.

Not changed: `table.rows.length` and `rowIndex` (a list per read), and `insertRow(rows.length)`, which builds the list.

## Measurements

Same machine, page and method as [the append entry](2026-12-27-dom-append-data.md). Instructions, 3 runs, spread under 0.25%.

| Case | Before | After | |
|---|---|---|---|
| `insertRow(-1)` n=10 | 5.8 M | 5.8 M | |
| n=2,500 | 342.4 M | 22.0 M | 15.6x |
| n=10,000 | 4,994 M, 540 ms | 64.8 M, 10 ms | 77x |
| `insertRow(0)` n=5,000 | 1,284 M | 34.2 M | 37x |
| control `createElement` + `appendChild` n=10,000 | 72.4 M | 72.4 M | |
| REALISTIC data table, n rows, `insertRow(-1)` + 5 `insertCell(-1)` + `textContent` | | | |
| n=20 | 7.1 M | 7.0 M | |
| n=500 | 48.0 M | 32.8 M | 1.5x |
| n=2,000 | 326.8 M | 118.2 M | 2.8x |
| n=10,000 | 5,536 M | 590 M | 9.4x |
| control, same table with `createElement` | 134.6 M | 134.5 M | |

Below 3x for a table of 2,000 rows, because the cost of making the cells and the text is the same on both sides: the new code is under the
control at 2,000 rows (118 M against 134 M). The quadratic part is gone.
Old device (`CPUQuota=25%`): `insertRow(-1)` 5,000 rows, 0.58 s to 0.01 s.

## Tests

`crates/bare/src/browser_table_edges_tests.rs` (6). A random table (sections in any order, direct rows, text and comments between, nested tables,
cells) and 300 random edits (`insertRow` at -1, 0, last, last-1, random, out of range; `deleteRow`; section `insertRow`; `insertCell`; `deleteCell`),
each one checked against `table.rows` as it was before. The markup after the edits of 6 seeds is a digest from the old code, and the new code gives the same.
Also the order thead, tbody, tfoot with the source order reversed, an empty table, a table with a `tfoot` only, nested tables, the error texts, and a
time guard (12,000 inserts under 5 s; the old code needs 7.9 s in a test build).

## Not tested

`insertRow(i)` for 0 < i in a table of 100,000 flat children (reads the list). Table layout after edits (unchanged path).
