# A hit test of a script reads the boxes around the point

`elementFromPoint`, `elementsFromPoint`, `caretPositionFromPoint` and the click check of the agent walked all the boxes of the page
for each point. The mouse of the page already skipped each box whose bounds do not hold the point. Now all of them do.
The bounds are made at the first point after a layout, and stay with that layout (`Lay::extents`).

## A bug in the mouse path

The skip also left out a box that clips and that holds a `position: fixed` box in the tree. The fixed box is painted with that box,
so its place in the order was wrong: the list could have a wrong element on top. `Hit::holders` keeps these boxes in the walk.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base `20fed1f1e`. `instructions:u` of `bare-drive`, whole run,
in millions. Each build ran 3 times. The runs differ by 1 M or less.

| Page with 4,000 rows | Before | After |
| --- | --- | --- |
| 4,000 calls of `elementFromPoint` | 6,884 | 193 |
| the same with a fixed header | 6,897 | 210 |
| 50 calls, each after a style change | 399 | 340 |
| 200 calls of `caretPositionFromPoint` | 201 | 196 |
| 1 call | 171 | 170 |
| no call | 170 | 170 |

One call was about 1.7 M and is about 6 k. The cost now grows with the number of calls, not with calls times rows.

186 cost rows (`geometry_load`, `scroll_load`, paint and `bare-stress`): none is over the rule. `scroll_load 10000 300` is 15.6% lower
and `scroll_load 1000 300` is 2.1% lower.

## Checks

- `crates/paint/tests/hit_bounds.rs`: 600 random pages with 180 points each give the same list with and without the bounds. A longer
  run of 30,000 pages gave no difference. Before the fix of the bug, 507 points of that run differed.
- `browser_point_bounds_tests.rs`: points between changes of style, transform, position, scroll and tree.

## Not done

`caretPositionFromPoint` still scans the boxes two times to find the text.
