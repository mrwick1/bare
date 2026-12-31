# The first layout of a long page starts with its scrollbar

A page that is higher than the window has a vertical bar, and the bar takes 15 pixels of the width. The first layout did not know it: it laid out the page at the full width, saw that the content is too high, and laid out the page again. So each
long page paid for two whole layouts before its first picture.

## Design

Chrome starts the first layout with the bar when `overflow-y` is `auto`. We do the same for a page with 1,000 nodes or more (`LONG_PAGE`). The layout stays when the content is 3 windows high or more. Else the page is laid out as before:
the full width first, then the bar. So a page near the height of the window gets the same bars as before.

A page with 1,000 nodes that is less than 3 windows high pays one more layout, one time. A page with `overflow: hidden` on the root or the body does not try.

Later layouts start with the bars of the last one, as before.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs of each, load and picture of the public page. Before: main 1378d1b71. Both sides were built on the Mac. M is a million instructions.

| Page | Before (M) | After (M) |
| --- | --- | --- |
| docs.python.org, `os` | 1,543 to 1,549 | 1,337 to 1,341 (-13%) |
| doc.rust-lang.org, `Vec` | 2,679 to 2,687 | 2,313 to 2,322 (-14%) |
| tailwindcss.com | 8,248 to 8,348 | 7,929 to 8,400 (within the spread) |
| github.com/rust-lang/rust | 5,995 to 6,233 | 5,801 to 5,994 (-3%) |
| MDN, `display` | 8,452 to 8,810 | 8,580 to 9,035 (within the spread) |
| Wikipedia, `Web_browser` | 1,887 to 1,913 | 1,885 to 1,945 (within the spread) |

The pictures are the same, pixel for pixel. Peak memory does not move.

59 cost rows (`browser_load`, `animate_load`, `style_load`, `observer_load`, `scroll_load`, `geometry_load`, `cssom_load`, `range_load`, `sticky_load`, `shadow_load`): none is over the rule, the mean is 0.36% lower.

## Checks

- `browser_page_bar_tests.rs`: a long page is laid out once and has the width of a short page that needs a bar. Seven pages with many nodes that fit in the window have no bar. A wide and long page has both bars. The bar goes when the content goes.
- 419 tests with `page_bar`, `scroll`, `browser_geometry`, `browser_layout`, `kept_read`, `viewport`, `intersection`, `page_` or `client` in their name pass.
