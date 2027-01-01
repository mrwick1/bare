# The nearest `lang` of a node is kept until the tree changes

`:lang(xx)` needs the nearest `lang` attribute above an element. Each rule walked up for each element that it could match, and made a lowercase
copy of the attribute for each language. Sites with many languages have hundreds of such rules, and the attribute is most often on `<html>`, so
each walk went to the root. On apple.com this was 9.2% of all the work of open, snapshot, screenshot and scroll.

`Document::nearest_with` now keeps the answer for each node on the way, until the revision of the tree moves. `:dir()` uses it too. The
comparison makes no copy.

Memory: 4 bytes for each node and name, only on a page with such a rule.

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. 3 runs.

| Case | Before | After | Change |
|---|---|---|---|
| 400 `:lang()` rules, 300 deep paragraphs, 50 restyles, `bare-drive`, instructions (spread 0.01%) | 584.5 M | 383.6 M | -34.4% |
| apple.com: CPU of open, screenshot, scroll and 4 s idle | 462 to 473 ms | 435 to 447 ms | about -6% |

14 cost rows (`style_load`, `sheets_load`): mean -0.008%, none over the rule.

A test makes 400 random changes (attributes, moves, shadow roots) and compares every node with a plain walk.
