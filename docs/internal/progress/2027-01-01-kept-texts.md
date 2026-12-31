# Make only the generated boxes that moved (2027-01-01)

## Problem

Before each layout, `generated::sync` makes the text of all `::before` and `::after` boxes. When one box asks for a counter, it walks all elements.
A page that animates lays out at each frame, so it paid for all of this at each frame. On tailwindcss.com this was 12% of all instructions.

## Change

- The cascade writes down which boxes have another style, and if a counter can have another value (`generated::Last`).
- `sync` makes only these boxes when the tree and the attributes are the same.
- The document counts the changes of its generated nodes (`pseudo_stamp`). The styles of the scripts and those of the window take turns on one
  document. When the two want the same boxes, no one makes them again.
- A `::first-letter` is looked for at each `sync`, as before.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base 922e3adcc. Launch to picture, 3 runs, million instructions (median, spread).

| Page | `sync` before | `sync` after | Whole run before | Whole run after |
| --- | ---: | ---: | ---: | ---: |
| tailwindcss.com | 706 (704-759) | 50 (45-60) | 5,936 (5,883-6,096) | 5,416 (5,409-5,806) |
| Wikipedia, Rust article | 118 (117-129) | 78 (69-93) | 2,693 (2,618-2,768) | 2,694 (2,501-2,709) |
| github.com/torvalds/linux | 7 (4-8) | not measured with the last commit | 5,178 (5,175-5,217) | not measured with the last commit |

The whole run on Wikipedia moves more by itself than this change does.

## Checks

- `generated_moved_tests`: two equal documents get the same 400 random changes (classes, styles, attributes, nodes, texts, animations), with 24 seeds and
  3 sheets. One keeps its boxes, the other makes all again. The texts, the colors and the first letters are the same.
- The tests of `bare-css`, and those of the other crates that name generated boxes, layout damage, frames and motion.
- 47 cost rows of style, sheets and text (glibc): no row over +0.11%, mean -0.012%.

## Not done

A page with container queries styles and lays out twice in each frame of an animation (about 18% of tailwindcss.com). This is in the notes as the next step.
