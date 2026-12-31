# The first frame of a page styles it once, also with web fonts

Pages were styled and laid out from nothing more than once before their first picture.

- The set of `@font-face` faces was made after the first frame. So the page got a frame with no set, and then a second one that asked for the files.
- A face that loads moves the key of the frame. The frame then made a new cascade of the whole page, although no style changed.
- A page with an animation made two cascades for each new frame: one to find the animation, and one with its values. The first read of a script made one more.

## Design

- `Page::render_all` makes the face set between the cascade and the layout. The first layout then has the set, and asks for the files that it needs.
- The cascade of a window frame now keeps what `restyle` needs (`Built::read`), as the cascade of a script read does. The next cascade of the same rules updates it for the changes: the values of an animation, a new face for `ex` and `ch`, or an edit.

A face that loads still lays out the whole page.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs of each, load and picture of the public page. Before: main 1378d1b71. Both sides were built on the Mac. M is a million instructions.

| Page | Before (M) | After (M) |
| --- | --- | --- |
| docs.python.org, `os` | 1,545 to 1,550 | 1,166 to 1,167 (-25%) |
| doc.rust-lang.org, `Vec` | 2,559 to 2,688 | 2,098 to 2,100 (-18% to -22%) |
| tailwindcss.com | 7,868 to 9,715 | 6,760 to 7,152 (-9% to -30%) |
| github.com/rust-lang/rust | 5,916 to 6,604 | 5,982 to 6,244 (within the spread) |
| MDN, `display` | 8,459 to 9,017 | 9,016 to 9,080 (no gain) |

The pictures are the same, pixel for pixel. Peak memory stays within the spread (54 to 56 MB for `Vec`).

Cost rows of `browser_load`, `animate_load`, `style_load`, `loader_load`, `observer_load`, `scroll_load`, `geometry_load`, `resources_load` and `session_load`: 56 rows, none over the rule (mean -0.009% under glibc). The tool skips jemalloc when glibc is within
the rule.

## Checks

- `page_first_frame_tests.rs`: a page with a face makes 1 cascade and 1 layout for its first frame, and 1 more layout when the face loads. A page with an animation makes 1 cascade, and a script that reads after the frame makes none. Each frame is compared
  with one from a new cascade. All three tests
  fail on main.
- 145 tests with `fonts_`, `font_`, `browser_motion`, `layout_damage`, `computed_frame` or `first_letter_kept` in their name pass.
