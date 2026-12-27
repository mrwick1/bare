# Paint order of `::before` and `::after`

2026-12-27

A positioned `::after` box was painted under the positioned children of its element. Chrome paints it over them.

The painter sorts positioned boxes by their path in the tree. A `::before` or `::after` box has no parent in the DOM, so its path was empty and it always came first. The path now goes through the element of the box: `::before` comes before all children, `::after` after them. The hit test uses the same order. A fixed `::before` or `::after` box now also counts as inside its element.

## Pages

Pixels that differ from Chrome, 1280x900, real fonts:

| Page | Before | After |
| --- | ---: | ---: |
| nodejs.org/en | 8,569 | 1,714 |
| lab page `zpos` | 12,960 | 0 |

debian.org, go.dev, github.com, web.dev and react.dev did not change.

## Cost

Instructions for one frame: 0.1% more on a lab page with 9,000 absolute boxes, 1,000 of them `::after` (`posmany`), and -0.1% on nodejs.org.
