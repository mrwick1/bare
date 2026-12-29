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
- A `@property` in a new sheet restyles the whole page. One that replaces an earlier `@property` builds the rules again, because the order counts.

Other designs that we looked at:

- One index for each sheet, also for the small ones. Reddit has trees with many small sheets, so the match of each element would look in more tables.
- Keep the parsed sheet and build the index of each list from it. It saves the parse, but the memory and the index work stay lists x sheet size.

## Numbers

NUMBERS

COST

## Checks

- `browser_tree_rules_tests.rs`: random pages with sheets that come, go, change and move, in the page and in the trees. After each change, all styles must equal the ones of new rules.
CHECKS
