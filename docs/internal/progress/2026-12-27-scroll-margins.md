# Scroll size: margins, end padding and boxes that do not scroll

2026-12-27

`scrollWidth` and `scrollHeight` left out the margins of the content. The thumb of the side bar of a W3C page was 1 px too long, and a script that
scrolls by `scrollHeight` stopped short.

## Changes

- `scroll::areas` follows the inflow bounds of Blink: the margin boxes of the own children, then the end padding. What sticks out of a child gets no
  padding after it. The last margin of block content can go through many boxes, so layout gives that end (`Layout::bars`, only when it does not fit).
- An `overflow: auto` box gets a scrollbar for a margin that goes out on the right, and for what sticks out of a child at the bottom
  (`block::overflows`). Content inside a child can use the end padding first.
- `scrollWidth` and `scrollHeight` of a box that is no scroll container count what sticks out of it (`scroll::reach`).

A lab page with 52 boxes gives the numbers of Chrome 159 for `scrollWidth`, `scrollHeight`, `offsetHeight`, `clientWidth` and `clientHeight` in 51 of them.

## Result

www.w3.org, CSS Grid at 1280x900: 169 to 147 pixels that differ from Chrome. The other pages of the set that ran do not change.

## Cost

42 rows of `bare-stress run` (overflow, block, text) against 8a5fb60c1. Over +0.5% under both allocators:

| Row | glibc | jemalloc |
| --- | --- | --- |
| overflow-auto-fits 2000 | +0.91% | +0.86% |
| overflow-auto-fits 20000 | +1.01% | +1.00% |
| overflow-long-log 20000 | +0.69% | +0.68% |
| overflow-long-log 200000 | +0.71% | +0.70% |
| overflow-many-auto 2000 | +0.71% | +0.70% |
| overflow-many-auto 20000 | +0.76% | +0.76% |

The first version had +2.4%. The children with the same style now read their margins once. The rest is the new work: the margin and the bottom edge of
each child of an `auto` box. The full run of 180 rows before that change had no other row over the rule.

## Not done

- The right margin of an inline box counts in Chrome and not here.
- A percent margin or a percent inset counts as 0.
