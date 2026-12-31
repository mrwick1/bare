# A page with shadow DOM asks a bit, not a map, for each parent

On a page with shadow DOM, each step to the parent, child or sibling in the flat tree looked up hash maps: is the parent a host, is it a shadow root, is it a slot. Style and layout take these steps for each element. The lookups were 3% to 6% of the instructions of MDN, Tailwind and the Rust docs.

`Slots` now keeps one bit per node for "is a host, a shadow root or a slot". A step reads the bit first. Only a node with the bit set pays for the maps. A page with no shadow DOM does not reach this code, as before.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Base: main 1af661508. One visit per run, until the picture.

| Page | Before | After | Runs |
| --- | --- | --- | --- |
| Rust `Vec` | 1,664 M | 1,618 M | 3 |
| github.com/rust-lang/rust | 5,404-5,515 M | 5,303-5,462 M | 4 |
| MDN `display` | 5,171-5,765 M | 5,205-5,457 M | 4 |

The MDN page and the GitHub page change between visits, and their ranges overlap.

Cost rows (`shadow_load`, `browser_load`, `geometry_load`, `nodelist_load`): 34 rows, none over the rule, mean -0.01%.

## Checks

240 tests of `bare-html` pass, 138 tests of `bare` for shadow roots, slots and custom elements pass, and 27 tests of `bare-css` pass. The last commit only moves one function out of line; `tools/ship.sh` runs the tests again on it.
