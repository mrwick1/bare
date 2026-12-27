# A page that is only built does not pay for the style source counter

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base: `0d1d909f9`. Counts are callgrind instructions of `bare-stress`, one run
for each build (callgrind gives the same count at each run).

## Problem

The full cost matrix of main showed small growth in the rows that build many nodes. `Document::link`, `detach`, `set_attr_atom` and
`remove_attr_atom` tested each node for `link`, `style` or `base` to move `sheet_revision` (see [2026-12-27-turn-feed.md](2026-12-27-turn-feed.md)).
`sized_with` in `bare-layout` asked for the layout context of the same box three times.

## Change

- `Document` records the first read of `sheet_revision`. Before that read nobody can see the number move, so the four places skip the test.
- `sized_with` asks for the context once.

## Result

| Row | Before | After | Change |
| --- | --- | --- | --- |
| `block-wide 20000` | 120.66 M | 118.84 M | -1.5% |
| `boxes-display-none 20000` | 316.10 M | 315.22 M | -0.3% |
| `inline-block-in-inline 20000` | 220.21 M | 217.89 M | -1.1% |

`Document::link` goes from 2.32 M to 2.02 M in `block-wide`, and `Tree::style` from 4.48 M to 3.36 M. No measured row grew.

A page with a live session reads the number, so it still pays the test after the first read.

Tests: all tests of `bare-layout` and `bare-html` pass. Not run: the full matrix (it runs on main after this batch).
