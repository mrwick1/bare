# A frame in a frame loads

2026-12-29

A page in an iframe that holds an iframe itself did not run at all: no script, no inner frame, and one diagnostic, "the window could not be set up".

The setup of the realm defined `window.top` for a page with an iframe, and `top` cannot be defined again. The setup of the child page then failed. `top` is now made at its first read, as on a page with no iframe.

Two more changes were needed:

- A turn of a frame that only moved its own frames on now counts as work. Without this, a frame with no script of its own did not get `load`.
- A page holds itself once, as in Chrome. The inner frame stays empty when its URL is already on two pages above it. Without this rule, a page that embeds itself twice would make 256 pages.

Three tests of `browser_child_tests.rs` that were ignored since the change to Vex pass again.

## Cost

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Median of 5 runs by turns. Before is main de5219a7e.

| Page | M instructions | Requests |
| --- | ---: | ---: |
| no iframe | 8.54 → 8.54 | 1 → 1 |
| one iframe | 11.94 → 11.94 | 2 → 2 |
| an iframe with two iframes | 11.94 → 18.46 | 2 → 4 |
| an iframe that holds itself twice | 15.06 → 15.40 | 3 → 3 |

The third page costs more because its frames now load.
