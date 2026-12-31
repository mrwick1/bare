# Fonts and CSS pictures are asked for while the page still loads

## Problem

A page asked for its web fonts and its CSS pictures at its first frame. A driver makes that frame after `load`. So the files came one after the
other: all scripts first, then the fonts. On kubernetes.io the fonts cost one more round trip after the last script.

## Change

- `settle` calls `Page::look_ahead` when nothing runs and the page still waits for its network.
- The look makes the cascade without animations (`Dom::cascade_ahead`), one time for each document. It asks for the faces of the text and for the CSS
  pictures. It makes no layout and starts no transition.
- The first frame updates that cascade. It does not make a new one.
- `text_requests` marks all ASCII letters that a face covers when it asks for that face. The walk then skips them.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Base: 8f9369998. Release `bare-drive`: open the page, wait, take a picture.
5 runs for each side, one side after the other. All pictures are the same.

| Page | Time before | Time after | Instructions |
| --- | --- | --- | --- |
| kubernetes.io | 1.52-1.75 s | 1.32-1.38 s | 1,105-1,113 -> 1,097-1,107 M |
| Rust `Vec` page | 0.92-1.38 s | 0.87-0.95 s | 1,116-1,128 -> 1,155-1,167 M (+3%) |
| astro.build | 0.45-0.77 s | 0.40-0.64 s | 850-916 -> 806-883 M |
| svelte.dev | 1.68-1.98 s | 1.55-1.88 s | 7,478-7,482 -> 7,487-7,496 M (+0.1%) |
| MDN `display` | 1.85-3.13 s | 1.81-2.31 s | not stable on both sides |

An earlier build of this change showed no clear difference on getbootstrap.com, npmjs.com, react.dev, theguardian.com, stripe.com and linear.app.

The Rust page pays 40 M instructions more. Hypothesis: its scripts change classes after the look, so the first frame styles a part of the page
again.

Cost rows: 42 rows (`browser_load`, `style_load`, `resources_load`, `loader_load`, `session_load`), glibc only. None is over +0.5%.

## Checks

- `page_look_ahead_tests.rs`: 4 new tests. The fonts and the picture are asked for before `load`, with no layout. A change after the look is in the
  first frame. The look starts no transition and no animation. A page without its style sheet does not ask for a wrong face.
- 144 tests of fonts, pictures and transitions pass, 3 times.
- Not run: the full `bare` tests.
