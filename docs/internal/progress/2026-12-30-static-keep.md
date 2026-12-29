# A block with an absolute box inside keeps its layout

After a change, layout uses the old result of each block that did not change. A block with a `position: absolute` box inside could not do that when the place of the box comes from the flow (no `top` or `left`).
Such boxes are common: menus, badges and icons. Each of these blocks was laid out again after each change of the page.

Now the kept result also has the places of these boxes in the flow, and the page places the boxes again from them.

Two old bugs are fixed too. A box inside columns was placed twice. An item of a flex box that a column cuts was used from the kept result with the wrong height.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base bb6899bb7, instructions, 3 runs each.

| Case | before | after |
|---|---|---|
| Local page: 2,000 rows with an absolute box each, one text change and one read in each of 60 frames, whole run | 6,432 M | 2,056 M |
| The same page, boxes in the flow | 878 M | 879 M |
| edition.cnn.com load, layout after a change | 2,788 to 3,165 M | 2,156 to 2,570 M |
| github.com load, layout after a change | 2,788 to 3,237 M | 2,084 to 2,636 M |
| stripe.com load, layout after a change | 3,808 to 4,498 M | 3,320 to 4,310 M |

Cost rows: 200 rows, base bb6899bb7, glibc. Mean change -0.016%, no row over the rule.

## Checks

- `keep_static_tests.rs`: random changes give the same boxes as a full layout. 150 more seeds ran by hand.
- 281 tests of `bare-layout` passed. The tests of the two old bugs fail without their fixes.
- Known and not changed: the marker of a list item can be 3 px off after a change (seeds 5189 and 5493 of the random test, also on the base).
- Screenshots of ten sites, 5 loads for each build: cnn.com, linear.app, a Wikipedia page and developer.mozilla.org are always the same. vercel.com, github.com, notion.com and theguardian.com have two
  or more versions of the page, and main shows them too. www.reddit.com and stripe.com are different at each load, also on main, so they prove nothing.
