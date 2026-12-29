# The slot assignment stays until something changes it

A page with shadow trees has a table that says which `<slot>` shows which child of a host. Each change of the page dropped this table, also a change that no slot can see, such
as a `data-` attribute on another element. The next event, `assignedSlot` or size read made the table again from all shadow trees. The work was changes x components.

Now the table stays. Only these changes drop it: a node goes in or out directly under a host, a subtree with a `<slot>` goes in or out, a `slot` attribute changes, or the `name` of a `<slot>`
changes. The look for a `<slot>` in a subtree stops after 64 nodes, and then the table is dropped. A look-up of the parent in the shown tree reads one hash table and not three.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base a1140a515. Instructions of a whole run, 3 runs each, spread below 0.1%. The page has 1,000 components with two slots
each, and makes 1,200 attribute changes with one read after each.

| Read after the change | before | after |
|---|---|---|
| `assignedSlot` | 4,020 M | 114 M |
| An event that bubbles through the shadow trees | 4,033 M | 131 M |
| `offsetWidth` | 4,302 M | 390 M |
| No read | 102 M | 102 M |
| `offsetWidth`, page with no components | 77 M | 77 M |

Reddit and GitHub use shadow trees too. The gain on a normal load of them is small, and we did not measure it well enough to give a number.

Cost rows a1140a515 to this change: 208 rows, mean +0.027%, none over +0.5%.

## Checks

- `dom/slots_kept_tests.rs`: 2 tests. In a test build of `bare-html`, each read compares the kept table with a new one, also in a test with random changes.
- 235 tests of `bare-html` passed. 151 tests of `bare` about shadow trees, slots, custom elements and templates passed with the same comparison on.
- Three changes that break the fix on purpose each made a test fail.
- Screenshots, 5 loads for each build: github.com, vercel.com, www.youtube.com and a Wikipedia page show the same pages as the base. www.reddit.com is different at each load, also on the base.
