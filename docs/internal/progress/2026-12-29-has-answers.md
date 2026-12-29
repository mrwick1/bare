# The styles keep the answers of `:has()`

2026-12-29. Design: `../design-has-restyle.md`, option 2.

A change that an argument of `:has()` could read restyled the whole page, except when `:has()` stood in the last part of the selector. So one `body:has(.open) .menu` rule made each class change cost a full cascade.

Now the matcher writes down each answer while a cascade runs: this `:has()`, this element, yes or no (`has_answers.rs`). After a change, `RuleSet::has_roots` asks again only for the elements above the change, and restyles only what reads an answer that moved. Most changes move no answer.

One cascade also asks each question only once. `body:has(.x) p` tested `body` again for each `p`.

## What asks more

- A `:has()` with `+` or `~`, one that reads above its element, and one that reads the state of a form field: a change can move the answer of any element. All the kept answers of that `:has()` are asked again.
- An element that moved to a new place loses its answers of those kinds.
- More than 262,144 answers: the page goes back to full cascades.

## Real pages

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Open and a screenshot, 3 runs each, by turns. Before is main with #1602 and #1603. Each cell is the median and the range.

| Page | G instructions | Whole cascades | CPU ms |
| --- | ---: | ---: | ---: |
| amazon.com | 63.6 (59.3 to 75.0) → 44.6 (41.5 to 48.7) | 401 → 78 | 7,246 → 5,304 |
| nytimes.com | 125.6 (122.3 to 127.0) → 98.5 (98.5 to 102.2) | 84 → 40 | 12,820 → 10,123 |
| cnn.com | 57.8 (57.0 to 60.6) → 51.5 (50.8 to 52.4) | 49 → 28 | 6,298 → 4,820 |
| stripe.com | 30.4 (30.3 to 34.0) → 29.5 (29.4 to 34.2) | 29 → 24 | 3,188 → 3,142 |

stripe.com is inside the noise.

Screenshots, before and after: nytimes.com, cnn.com and Wikipedia have the same pixels. github.com, amazon.com and stripe.com move by themselves (a typed headline, a carousel, a counter). After 12 s github.com has the same pixels on both sides. amazon.com and stripe.com differ as much between two runs of the old build. One amazon.com run got another version of the page from the site.

## Checks

A random test makes changes to a tree with 4,000 rounds of rules, and compares each partial restyle with a full cascade. 236,014 partial restyles were equal to the full one.

## Cost rows

24 rows of the `style`, `cssom`, `shadow`, `cascade` and `css` groups. No row is over the rule. Mean change: glibc +0.037%.

## What still makes whole cascades

- A script read while a drawn frame holds the same styles.
- A sheet that a script adds.
- A node that comes or goes when a rule has `+`, `~` or `:nth-child()`: the whole parent.
