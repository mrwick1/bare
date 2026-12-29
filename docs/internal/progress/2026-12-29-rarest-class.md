# A rule goes under its rarest class

2026-12-29

The cascade keeps the rules in lists: one for each id, class, attribute name and tag. An element reads only the lists of its own names. A rule went under the first class of its last part. On airbnb.com each rule starts with the same class (`.dir.atm_a`, `.dir.atm_b` and thousands more), and most elements have `dir`. So each element tested all rules.

Now a rule goes under the class with the shortest list. Two more kinds of rule had no list of their own, and each element tested them:

- `:is(.a:hover, .a.b)` and `:where(...)`: the rule now goes under a key of each argument. nytimes.com has 371 such rules.
- `:root`: only a root element reads these rules now.

An element can get a rule with `:is()` twice, from two lists. The matched rules are sorted, and now a repeat is removed.

## Real pages

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs each, by turns.

airbnb.com: open, wait until a home shows (`for 2 nights`), then a screenshot. Both builds have the console fix of #1602: without it the faster build often stopped early, and its numbers looked 8 times smaller for that reason. The site sends one of two versions of its page, so the spread is large.

| airbnb.com | Before | After |
| --- | ---: | ---: |
| G instructions | 142.0 (134.9 to 260.2) | 43.5 (36.2 to 53.8) |
| CPU ms | 10,809 (9,953 to 17,732) | 4,463 (4,046 to 4,804) |
| ms to the homes and the screenshot | 13,963 (13,314 to 20,421) | 8,227 (7,606 to 9,647) |

The other pages: open and a screenshot. Before is main d2b94550a. The pages change from run to run, so the last column is the best one to compare: the instructions of one whole cascade for each element.

| Page | G instructions | CPU ms | per element |
| --- | ---: | ---: | ---: |
| airbnb.com | | | 1,535,638 → 110,515 |
| nytimes.com | 143.1 (133.5 to 147.5) → 122.3 (120.5 to 124.0) | 13,797 → 11,903 | 107,747 → 72,401 |
| cnn.com | 58.8 (58.4 to 60.1) → 57.6 (55.4 to 59.6) | 5,109 → 4,994 | 119,520 → 113,171 |
| apple.com | 6.37 (6.21 to 6.61) → 6.56 (6.10 to 6.57) | 725 → 727 | 83,955 → 82,423 |

apple.com did 5 to 11 cascades in a run, on both sides.

Screenshots of apple.com, a Wikipedia article, a GitHub repository, tailwindcss.com and react.dev have the same pixels before and after. nytimes.com differs by 321 pixels, and two runs of the old build differ by 74,249. The airbnb.com screenshot was looked at: the homes and their pictures are there with no scroll.

## Test page

1,000 elements, 4,000 rules, 10 sheets added by a script. Median of 5 runs.

| Rules | ms | M instructions |
| --- | ---: | ---: |
| `.dir.a1` | 1,467 → 235 | 16,112 → 427 |
| `.a1.dir` | 236 → 236 | 419 → 423 |
| `.a1` | 234 → 234 | 399 → 402 |

## Cost rows

24 rows of the `style`, `cssom` and `shadow` groups. Mean change: glibc +0.14%. One row is over the rule:

| Row | glibc | jemalloc |
| --- | ---: | ---: |
| `shadow_load two 10` | +0.708% | +0.652% |

It is a fixed cost of about 0.5 M instructions for each page, when the rules go into their lists. With 100 roots the same row is +0.22%.
