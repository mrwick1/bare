# A script read copies the styles that a frame holds

2026-12-29

A window frame and a script read (`offsetWidth`, `getComputedStyle`) can hold the same styles of the page. After a change, the read updates its styles in place. It could not do that while the frame held them too, so it styled the whole page again.

Now the read takes a copy and updates the copy. A copy of the tables costs far less than a cascade. The next read owns the copy alone, and updates it in place. The shared layout is dropped with the copy, because the address of the styles is its key.

## Real pages

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Open and a screenshot, 3 runs each, by turns. Before is #1604. Each cell is the median and the range.

| Page | G instructions | Whole cascades | CPU ms |
| --- | ---: | ---: | ---: |
| nytimes.com | 101.4 (97.3 to 103.3) → 93.2 (89.1 to 97.5) | 43 → 27 | 10,416 → 9,541 |
| theverge.com | 58.7 (46.7 to 59.8) → 54.7 (43.7 to 56.6) | 47 → 27 | 6,015 → 5,881 |
| cnn.com | 58.5 (49.4 to 64.9) → 51.7 (48.3 to 58.1) | 29 → 23 | 5,616 → 4,941 |
| notion.com | 40.3 (40.0 to 40.7) → 39.2 (37.2 to 39.8) | 34 → 22 | 3,892 → 3,735 |
| amazon.com | 45.5 (44.1 to 47.0) → 43.4 and 45.0 | 75 → 47 and 37 | 4,598 → 4,102 and 4,290 |

One amazon.com run after the change got an almost empty page (0.1 G instructions), so that row has two runs. The number of whole cascades is the steady result. The totals of the first three pages also move by themselves by 6% to 26%.

Screenshots of nytimes.com, theverge.com, tailwindcss.com, a GitHub repository and Wikipedia have the same pixels before and after.

## Cost rows

24 rows of the `style`, `cssom`, `shadow`, `cascade`, `css`, `geom` and `layout` groups. No row is over the rule. Mean change: glibc -0.016%.
