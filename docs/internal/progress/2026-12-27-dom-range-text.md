# `Range.toString()` walks the tree once

Part of the DOM growth hunt (`~/.cache/10wh/hunt/w2-dom/REPORT.md`, section 2). Base: `2b0c4784`.

## Problem

`range.toString()` and `selection.toString()` are quadratic in the text nodes under one parent: 10,000 text nodes, 939 M instructions, 210 ms.
Chrome: 0.5 ms.

## Cause

`range_text` already walks the nodes in tree order. For each text node between the ends it called `position` twice, and `position` walks the
siblings from the first child (`order`).

## Design

Two flags. `point_node` gives the first node at or after a boundary point in tree order: child `offset` of the container, else the node after
its subtree. The walk sets `started` when it reaches the start node and `ended` at the end node. A text node that is neither end container is
whole in the range when `started && !ended`. The work is linear in the nodes under the common ancestor. `Selection.toString()` uses the same
function (`range_text`), so it is fixed too.

## Measurements

Same machine, page and method as [the append entry](2026-12-27-dom-append-data.md). Instructions, 3 runs.

| Case | Before | After | |
|---|---|---|---|
| `Range.toString()` n=10 text nodes | 6.0 M | 5.9 M | |
| n=2,500 | 91.9 M | 20.7 M | |
| n=10,000 | 939.2 M, 210 ms | 58.9 M, 10 ms | 16x |
| control (build the nodes, no `toString`) n=10,000 | 57.3 M | 57.3 M | the range part: 882 M to 1.6 M |
| REALISTIC select-all of a table with 5,000 rows of 3 cells, `Range.toString()` and `Selection.toString()` | 573.6 M | 217.0 M | 2.6x |
| control, the same page with no `toString` | 209.3 M | 209.1 M | the `toString` part: 364 M to 8 M, 46x |

The page build is most of the realistic row, and it is the same on both sides. A copy of a long list costs now what building it cost.

## Tests

`crates/bare/src/browser_range_text_tests.rs` (5). Every pair of boundary points (6 random trees of text, comments and nested elements) against a JS reference that uses `comparePoint` (code that this change does not touch), for `Range.toString()` and for
`Selection.toString()`. Fixed cases: partial start and end nodes, comments, nested elements, start in the ancestor of the end container, collapsed
ranges, element containers with offsets, detached trees and fragments, a cut in a surrogate pair (U+FFFD, as before), and a time guard (8,000 nodes
under 5 s; the old code took 5.0 s in a test build).
The old code passed all of them except the time guard.

## Not tested

`getClientRects` and `getBoundingClientRect` of a range (other code). Ranges that cross a shadow root.
