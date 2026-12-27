# Boxes on a surface of their own

2026-12-27

Chrome draws some boxes on a surface of their own and then puts that surface on the page: a `position: fixed` box, a `position: sticky` box whose
scroller can move, and a box with `will-change: transform` (or `opacity`, `filter` and the like). The surface starts with clear pixels. A pixel at a
curved edge is thus rounded two times. Bare drew these boxes on the page itself. Their round corners were 1 or 2 levels away from Chrome.

## Change

- `Builder::surface` finds these boxes. `Builder::context` puts their items in a layer with full strength.
- The tile grid of a thin ring starts at the corner of the surface.
- `close_surface` keeps `backdrop-filter` and blend modes out of the layer, because they read the page behind it.
- `Builder::extent` skips subtrees with `opacity: 0` and boxes that are not visible. A closed menu no longer makes a layer larger.
- An opaque box with square corners that holds all of its inside gets no layer. No pixel can show the difference.

## Result

Pixels that differ from Chrome 159 at 1280x800:

| Page | Before | After |
| --- | --- | --- |
| getbootstrap.com album | 52 | 6 |
| react.dev | 632 | 300 |

The test page `surf` (20 boxes) went from 130 to 0.

Paint cost per frame, instructions in user mode, lowest of 3 runs, against main after #1563. The base does not have #1564 to #1566.

| Page | Change |
| --- | --- |
| bootstrap | +0.2% |
| vuejs.org | +1.1% |
| nodejs.org | +0.9% |
| react.dev | -4.1% to +18.1% in 3 comparisons: the page changes between loads |

No cost row covers painting.

## Not done

- `translateZ(0)` and other 3D transforms: Bare turns them into 2D transforms before paint.
- A box that is painted over a surface. Chrome can give it a surface too.
- A surface that is smaller than 512 px both ways is one tile in Chrome. Hypothesis from the sources: not checked.
