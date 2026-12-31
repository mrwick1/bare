# A custom element or a shadow root does not restyle the page

The document keeps a log of its changes, and the next read or frame restyles only what the log reaches. Two changes had no entry in the log and threw it away: the state of a custom element (`customElements.define` upgrades it, `:state()` changes) and
`attachShadow`. The next read then styled the whole page and laid out most of it. Pages define their elements one script at a time and read between: MDN styled the whole page 6 times in one load, GitHub 3 times, Tailwind and Vercel once.

## Design

- `Mark::State { el }`: the elements that `:defined` and `:state()` rules reach from `el` (`Scopes::state`). `:has()` with one of them follows the same mark.
- `Mark::Shadow { host }`: the host and all that is in it. The light children leave the flat tree.

The log is still thrown away when the parser moves nodes in bulk.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Before: main c6bb4a8cf. Both sides were built on the Mac. Load and picture, 5 runs each, empty caches. M is a million instructions.

| | Before | After |
| --- | --- | --- |
| MDN, CSS `grid` | 5,101 to 5,315 M | 3,816 to 4,367 M (-21%) |
| Tailwind | 6,432 to 6,950 M | 6,151 to 6,682 M (-5%) |
| GitHub, `rust-lang/rust` | 5,498 to 5,771 M | 5,431 to 5,550 M (-2%) |
| Vercel | 6,068 to 9,113 M | 6,118 to 9,313 M (no change in the spread) |
| Wikipedia, Rust | 2,549 to 2,740 M | 2,501 to 2,617 M (within the spread) |

The pictures of MDN, Tailwind, GitHub and Wikipedia are the same. The Vercel page has a moving picture, which differs between two runs of one build too.

60 cost rows (`browser_load`, `style_load`, `shadow_load`, `geometry_load`, `observer_load`, `cssom_load`, `attr_load`, `sheets_load`): none is over the rule, mean +0.005%.

## A bug found on the way

`Document::sheet_nodes` missed the style sheets in the shadow tree of a host with no light child when the host joined the page after the first read: the rules did not apply. `may_hold_sheet` looks at the shadow tree now.

## Checks

- `restyle_state_tests.rs`: 25 random pages with 60 steps of random states, `:state()` names, shadow roots, slots and class changes. After each step the restyled page equals a full cascade.
- `browser_element_marks_tests.rs`: after each change a read equals a fresh layout, and no cascade of the whole page runs.
- `the_sheet_list_has_the_sheet_of_a_host_with_no_light_child` fails without the fix.
