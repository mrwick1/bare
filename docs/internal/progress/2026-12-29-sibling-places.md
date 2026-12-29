# A node that comes or goes restyles only the siblings whose place a rule reads

2026-12-29

When a script added or removed a node, and any rule of the page had `:first-child`, `:nth-child()`, `+` or `~`, the page styled the whole parent again. For a `<div>` added to `<body>`, that is the whole page.

Now each compound that reads a place is in a table (`places.rs`), under a class or a tag that it needs. It knows on which side of the change its element is:

| Selector | Elements to look at |
| --- | --- |
| `+`, `:first-child` | the next one |
| `~`, `:nth-child()` | all after the change |
| `:last-child` | the one before |
| `:nth-last-child()` | all before the change |
| `:empty` | the parent |

An element is restyled only when it has the names of the compound, and its parent (or an element above) has the names of the compound on the left. The mark of a removed node now holds its two neighbours, so its place is known too. Text moves no place.

## Real pages

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Open and a screenshot, 3 runs each, by turns. Before is #1605. "Partial restyles" is all the style work that is not a whole cascade.

| Page | Partial restyles, M instructions | All, G instructions |
| --- | ---: | ---: |
| cnn.com | 8,175 (7,016 to 8,692) → 2,162 (2,122 to 2,252) | 47.2 (46.6 to 48.5) → 41.0 (41.0 to 43.6) |
| theverge.com | 5,791 (5,037 to 5,952) → 2,606 (821 to 2,628) | 56.4 (44.1 to 57.7) → 39.1 (28.7 to 53.1) |
| amazon.com | 878 (851 to 1,042) → 646 (620 to 706) | 43.4 (43.2 to 43.9) → 42.8 (40.9 to 45.5) |
| notion.com | 7,829 (5,497 to 8,231) → 7,672 (6,006 to 7,988) | 37.2 (32.7 to 40.3) → 38.1 (32.9 to 39.9) |
| stripe.com | 5,616 (5,580 to 5,665) → 5,334 (4,920 to 5,339) | 31.8 (31.3 to 32.2) → 31.5 (28.9 to 32.3) |
| nytimes.com | 2,141 (2,019 to 2,640) → 2,092 (1,654 to 2,112) | 94.8 (94.6 to 98.8) → 95.3 (94.6 to 95.5) |

theverge.com changes much from run to run: only its partial restyles are a result. The last three pages stay the same.

Test page: 4,000 rows, and a script adds 200 nodes to `<body>`, one by one, with a read of `offsetHeight` after each. The restyles take 163 M instructions, and took 3,240 M. The page takes 2.7 G, and took 5.8 G. 3 runs each, with no spread.

Screenshots of nytimes.com, cnn.com, theverge.com, bbc.com, tailwindcss.com, react.dev, a GitHub repository and Wikipedia have the same pixels before and after. On notion.com one pair differed by 54,811 pixels, in a run that also loaded other files. Seven more runs of each build all have the same pixels.

## Checks

A random test adds, removes, moves and renames nodes, with 34 kinds of rules that read places. After each step it compares the partial restyle with a full cascade. 6,000 rounds of 60 steps passed. They styled 21% of the elements. A second random test moves and renames nodes in pages with shadow trees: 12,000 pages passed (the test in the repository runs 300).

## Cost rows

30 rows of the `style`, `cssom`, `shadow`, `cascade`, `css`, `geom`, `layout`, `dom`, `html`, `mutation` and `platform` groups. No row is over the rule. Mean change: glibc +0.045%. The highest one is `cssom_load computed 1` with +0.36%.
