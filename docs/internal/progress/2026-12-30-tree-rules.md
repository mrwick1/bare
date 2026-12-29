# A sheet of the shadow trees is read once, and a change keeps the other rules

www.reddit.com loads with about 228 shadow trees, which have 23 different lists of sheets. One sheet of 248 KB is in each of the 23 lists. The rules of each list were read on their own, so
one build of the rules read 5.8 MB of CSS for 475 KB of different text. Also, a new page sheet or a new component between two others built all the rules again. A load built the rules 13 times.
That was 4.0 G of the 6.2 G instructions of style and layout.

## Design

- A tree has the number of its list of sheets. Trees with equal lists have one list, as before.
- A sheet of 4 KB or more has rules of its own, a `Unit`. Each list that has the sheet points to the unit. A smaller sheet goes in the index of the list: one more index for each small sheet
  costs more at each element than to read the sheet again.
- A sheet with a `@layer` is for one list only, because the order of the layers depends on the sheets before it.
- `update_rules` compares the old and the new sheets of each tree. It takes the lists out that nobody has now, and adds the new ones. The rules that stay keep their numbers, so the kept styles
  stay good. Then it restyles the hosts of the trees that changed, and what is in them.
- A `@property` in the sheet of a shadow tree does nothing, as in Chrome. Before, it registered the property for the page.
- A `@font-feature-values` in a tree builds the rules again.

Other designs that we looked at:

- One index for each sheet, also for the small ones. Reddit has trees with many small sheets, so the match of each element would look in more tables.
- Keep the parsed sheet and build the index of each list from it. It saves the parse, but the memory and the index work stay lists x sheet size.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of `bare-drive`, base 6bfdbf4ba, 3 runs each, instructions of the whole process. The spread is below 1%.
The pages start with 20 components, which share a sheet of about 174 KB, and run 60 frames.

| Page | Before | After |
|---|---:|---:|
| Load only | 965 M | 229 M |
| A new component at the end in each frame | 5,495 M, stops after 12 frames | 1,708 M |
| A new component at the start in each frame | 17,778 M, stops after 12 frames | 1,710 M |
| A new page sheet in each frame | 47,559 M | 1,071 M |
| Small component sheets | 1,759 M | 302 M |
| No components | 89 M | 89 M |

Before, the script of rows 2 and 3 used its step budget up, and the page stopped.

A real load of www.reddit.com, 3 runs in turn, medians: the builds of the rules 4.03 G before and 0.17 G after, all style and layout work 6.28 G and 2.28 G. One of the runs before made more
frames than the others (12.1 G). The pictures of youtube.com, github.com, linear.app, developer.mozilla.org, vercel.com and wikipedia.org are the same with both builds. reddit.com shows other posts
at each load.

The cost rows of style and layout: 224 rows, mean -0.146%. One was over the rule, `sheets_load dynamic 10` with +0.80%. After the last commit it has +0.49%, and no row is over.

## Checks

- `browser_tree_rules_tests.rs`: random pages with sheets that come, go, change and move, in the page and in the trees. After each change, all styles must equal the ones of new rules.
- 2,900 seeds passed on the first version, and 1,500 more on each of the two later ones.
- Three of four faults put in by hand are found. The fourth took one mark away that another part of the code also makes.
