# A read of a hidden element styles only its own way

`getComputedStyle` of an element inside `display: none` needs the styles of the way from the root down to it. `RuleSet::style_hidden` does this from the kept cascade. It gave up on a page where a shadow tree has its own sheet, or has a slot. Then each read of a hidden element styled the whole page again.

All of `<head>` is hidden, and so is each closed menu. A script that reads the style of every element is common in agent work. On github.com it made about 200 full cascades of 25 ms.

`style_hidden` now follows the tree of the cascade (`style_parent`) and matches with `match_shadowed`, as `restyle` does. The rules of the document, of the shadow tree, of the host, of the slot and of a part all count. It still gives up for a light child that no slot takes.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Base 0996593c3. A loaded page runs `getComputedStyle(e).color` on every element. 3 runs, in turns.

| page | elements | base | new | median gain |
| --- | --- | --- | --- | --- |
| github.com | 2,031 | 4,843-4,916 ms | 23-23 ms | 213x |
| vercel.com | 1,280-1,347 | 3,597-3,675 ms | 10-11 ms | 333x |
| figma.com | 1,555-1,702 | 13, 1,321, 1,625 ms | 13-14 ms | 94x |

One of the base runs of figma.com took 13 ms (cause not known). tailwindcss.com, linear.app, shopify.com, bbc.com, wikipedia.org and stripe.com took 12-63 ms before the change: they do not reach this case.

A page load without such a read is not faster. 18 cost rows of `cssom_load`, `shadow_load` and `style_load` are within 0.07% (glibc; the jemalloc side was skipped).

## Checks

- `hidden_shadow_tests.rs`: 40 random pages with nested shadow trees, slots, parts and changes. Each hidden element gives the same style as the whole cascade, and the styles of the page do not change.
- `browser_computed_hidden_tests.rs`: a script reads all elements and makes no new cascade. The old code fails it.
- Live: 15 properties of all hidden elements have the same digest in both builds on github.com (447 elements), vercel.com (514) and shopify.com (686). figma.com changes from run to run.
