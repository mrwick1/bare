# A script read after a change that moves no box lays nothing out

A script that reads a size after a change gets a layout of only the changed part (`Dom::layout_shared`). Three cases still laid out the whole page.

- The change moved no box: a node that is not in the page, or an attribute that a page with `content: attr()` reads. No box was marked, and "no box" was read as "not known".
- A CSS picture arrived. Only the marker of a list item takes its size from one, but each picture made a new layout.
- The page got new rules, so a new cascade. The layout after it kept nothing for the next one, so the next read was a whole layout too.

## Design

- No box of the page is marked: the last layout is put back (`layout_moved`), as after a change of a transform. A change of the form state is the exception: it can change the text of a control with `field-sizing: content`, and no mark names it.
- `Document::marker_image` notes which pictures a layout asked for. Only these move `css_pictures`.
- The first layout of a page keeps nothing, as before: it can be the only one. A layout after that keeps its results at once.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs of each, load and picture of the public page. Before: main 1378d1b71. Both sides were built on the Mac. M is a million instructions.

| Page | Before | After |
| --- | --- | --- |
| en.wikipedia.org/wiki/Web_browser | 1,861-2,041 M | 1,611-1,727 M |
| github.com/rust-lang/rust | 5,919-6,154 M | 5,530-5,807 M |
| tailwindcss.com | 7,938-9,240 M | 7,677-9,438 M |
| developer.mozilla.org, CSS `display` | 8,524-8,994 M | 8,626-8,829 M |

Wikipedia is 10 to 15% lower, github about 5%. The gain on the last two pages is inside the spread of their runs. The pictures are the same.

59 cost rows (`browser_load`, `animate_load`, `style_load`, `observer_load`, `scroll_load`, `geometry_load`, `cssom_load`, `range_load`, `sticky_load`, `shadow_load`): none is over the rule.

## Checks

- `browser_read_layout_again_tests.rs`: a node out of the page and a color make no layout, a control with a new value gets its size, a picture that no marker shows makes no layout and one of a marker makes one, and the layout after new rules keeps more
  than 500 fragments. Each read is compared with a new layout.
- 125 tests with `kept_read`, `layout_damage`, `frame_damage`, `first_letter_kept`, `geometry`, `scroll`, `rects`, `containers`, `field_siz` or `marker` in their name pass, and all 239 tests of `bare-html`.
