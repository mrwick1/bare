# A new parent style goes down only as far as the children read it

A restyle on real sites styled 10 to 20 times more elements than it changed. There were three causes, and all three are gone.

1. **A change of a parent styled its whole subtree.** An `opacity` on a list styled all rows, though no row reads it. Now two parent styles that give
   a child the same values are the same parent for the style cache (`Memo::heir`). When a parent changes only in values that children do not inherit, the
   walk goes on only to a child that asks for one (`opacity: inherit`, `Memo::own`). When the style of an element stays, the walk stops there.
2. **One container turned the style cache off.** On a page with any `container-type`, each element ran the full cascade, because a `cqw` depends on the
   place of the element. Now only a style that reads such a unit stays out of the cache (`Cx::asks_box`). airbnb.com, linear.app, notion.com, theverge.com
   and cnn.com have containers.
3. **An element with `style=""` had no cache.** Now the text is a part of the key, from the second time that it is seen. A text of more than 256 bytes stays out.

The merged sets of custom properties also stay from one restyle to the next.

## Memory

A page that writes a new `style` text in each frame gave a new entry each time. A restyle drops the texts when there are more than 4,096
(`new_style_texts_do_not_pile_up`).

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs each. Local page with 2,000 rows and 200 custom properties, 3 seconds, one change
and one size read in each frame, about 181 frames. The numbers are for the whole run.

| Each frame | before | after |
|---|---|---|
| q1 container + class toggle | 1,993 M | 1,902 to 2,031 M |
| q2 opacity on the parent | 1,994 M | 365 M |
| q3 the same, with a container | 1,997 to 2,073 M | 367 M |
| q4 three inline styles + class toggle | 8,043 to 13,052 M | 2,041 M |
| q5 inline styles that differ + class toggle | 12,217 to 14,343 M | 2,475 to 2,616 M |
| q6 class toggle | 1,991 to 2,075 M | 1,900 to 1,901 M |

Style work of one load and one screenshot of real sites, 3 loads each. The page is not the same at each load.

| Site (one load, 3 runs) | before | after |
| --- | --- | --- |
| stripe.com | 5,401 to 6,570 M | 952 to 1,475 M |
| notion.com | 7,311 to 7,622 M | 1,525 to 1,552 M |
| theverge.com | 4,026 to 4,268 M | 1,218 to 1,252 M |
| edition.cnn.com | 5,834 to 6,039 M | 4,601 to 5,006 M |

Cost rows (232 rows: `bare-stress`, style, sheets, shadow, `browser_load`, geometry, motion, container; base f79df06cf): the mean change is -1.9% with
glibc. `boxes-display-none` -57%, `flex-freeze-many` -48%, `table-percent-columns` -34%, `grid-stretch-boxes` -22%. Five rows are over the rule, not measured
at `codegen-units=1`:

| Row | glibc | jemalloc |
|---|---|---|
| grid-explicit-rows 5000 | +1.35% | +1.31% |
| grid-explicit-rows 50000 | +1.41% | +1.40% |
| table-collapse 10000 | +1.34% | +1.32% |
| table-collapse 100000 | +1.36% | +1.35% |
| sheets_load dynamic 10 | +1.18% | +0.93% |

In `grid-explicit-rows` each element has its own `style` text, so the look in the cache never finds one. The causes of the other two are not known.

## Checks

- `restyle_inherit_tests.rs`: random changes of classes, styles, the tree, shadow trees and containers, with rules that use `inherit` in many properties. Each
  restyle gives the same styles as a new cascade. It ran for 500 rounds on this version. With `Memo::own` off, or with the check of `cqw` off, it fails.
- Screenshots of 15 real sites against main.
