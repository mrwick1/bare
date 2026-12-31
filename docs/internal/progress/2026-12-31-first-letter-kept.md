# A first letter or first line rule no longer turns off kept layouts

A script that reads a size after a change gets a layout of only the changed part (`Dom::layout_shared`). A page with a `::first-line` rule in its sheets, or with an element that has a `::first-letter`, did not get this. Each read laid
out the whole page. The reason: the first letter of an element can go to a text far from the change, and no change names that text. Tailwind makes such rules, so tailwindcss.com made 301 of its 304 script layouts from nothing.

## Design

- `::first-letter`: a kept layout now also keeps the list of first letters (`Styles::letters`). Before the next layout the list is made again and compared. A text that got, lost or changed a first letter is laid out again, with the boxes above it. This
  is the design that counters and quotes use already (`Dom::moved_texts`), so the window frame gets it too.
- `::first-line`: no case is needed. Layout gives a first line style only to the text of the element itself (`Tree::line_style`). A change of that text, of its color or of the rule already names the element.
- A page that loses its last pseudo-element clears the list of first letters.

Another design: mark all boxes under an element with a `::first-letter` as changed. It needs no list, but a rule on `body` turns the gain off.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs of each. Before: main 05fc1bfbb. Both sides were built on the Mac. M is a million instructions.

| Page | Before (M) | After (M) |
| --- | --- | --- |
| tailwindcss.com, load and picture | 16,490 to 17,450 | 8,192 to 8,566 (2.0x) |
| 1,500 rows, 100 changes with a read, a `::first-line` rule that matches nothing | 7,380 | 539 to 540 (13.7x) |
| The same, a `::first-letter` on the list | 7,858 | 557 (14.1x) |
| The same, no such rule | 537 to 538 | 537 to 538 |

The pictures of tailwindcss.com are the same, pixel for pixel. stripe.com and the MDN page of `display` stay within their spread.

Cost rows of `browser_load`, `animate_load`, `style_load`, `scheduler_load` and `observer_load`: 37 rows, none over the rule (mean -0.076% under glibc). The tool skips jemalloc when glibc is within the rule.

## Checks

- `browser_first_letter_kept_tests.rs`: 200 rows keep more than 500 fragments with each kind of rule. The first letter goes to another row by the tree, the text and the style, and the rule comes, changes and goes on an ancestor. After each step all boxes
  are compared with a new layout. With the comparison of the lists turned off, two of these tests fail.
- The tests with `first_letter`, `kept_read`, `layout_damage`, `frame_damage`, `generated` and `pseudo` in their name pass, and all tests of `bare-css` and `bare-layout`.
