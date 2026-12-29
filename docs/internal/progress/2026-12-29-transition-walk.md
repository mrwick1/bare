# A change on a page with transitions looks only at what changed

When a page has a `transition`, an `animation` or a `@keyframes` rule, each change of the document runs `motion_seen`. It finds what starts and what ends. It walked all elements, and for each one it
made the list of the transitions: with `transition: all` that is a name and a list for each animatable property of each element, some hundred strings. For `* { transition: all .2s }` and 2,000 rows this was
700 M instructions for a change of one attribute.

Now an element is skipped when it has no transition and no animation. When it has one, and its style has the same values as before, no list is made: nothing can start. An element with a transition that lives
is read as before, because it can end there. Many elements share one style, so each pair of an old and a new style is compared once.

The walk still visits each element, and it still copies the styles for the next compare. Both are small now: about 1 M instructions for 8,000 nodes.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Instructions of the user part of `bare-drive`, 3 runs each, base main eb355b8a4 with #1615. A page of 2,000 rows for 3 s. A script changes one
attribute or one text in each frame, about 180 frames at 60 per second.

| Page | before | after | for one frame |
|---|---|---|---|
| no transition | 232, 231, 231 M | 232, 231, 232 M | - |
| one element with a transition | 1,418, 1,418, 1,418 M | 402, 402, 409 M | 6.6 → 1.0 M |
| 2,000 links with `transition: color`, an attribute | 2,351, 2,351, 2,351 M | 527, 527, 527 M | 11.8 → 1.6 M |
| the same, a text | 2,351, 2,351, 2,351 M | 528, 528, 528 M | 11.8 → 1.7 M |
| `* { transition: all .2s }` | 27,260, 27,260, 28,619 M in 38 frames | 782, 782, 782 M in 180 frames | 711 → 3.1 M |
| a CSS animation, a transform by script, two observers | 5,864, 5,863, 5,863 M | 4,854, 4,854, 4,854 M | 31.3 → 25.7 M |

Eight real sites (stripe.com, github.com, theguardian.com, react.dev, linear.app, notion.com, tailwindcss.com, vercel.com; 3 loads each side): seven are equal in every pixel. stripe.com moves all the time: 3,666 pixels
differ, and 7,582 differ between two loads of the base. The time to load them does not change by more than the runs differ.

Cost rows: 37 rows of style, browser, geometry, observers and scheduling: mean -0.055%, the largest is +0.068%. No row is over the rule.

## Tests

`browser_motion_walk_tests.rs`: 600 random changes (classes, colors, `calc()` sizes, transforms, filters, moves and removals of elements, `display: none`) on 24 elements with transitions and animations. The 530 events and
all values that the page reads have the hash that the old code gave. 147 tests of transitions, animations and computed styles passed.
