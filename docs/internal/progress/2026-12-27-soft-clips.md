# Clips with soft edges

2026-12-27

Shapes in SVG pictures, masks and round inset shadows had edges some levels away from Chrome. Three causes were left.

## Causes

1. Chrome paints in tiles. A small upright rectangle keeps its exact edges when a tile cuts it. Bare filled the cut part as a general shape.
2. Skia fills a shape in another way when an open clip cuts a pixel in part: always through the buffer of a row. Bare did not know which clips were open.
   A side of an upright clip that is less than 1/8 px from a whole pixel goes to that pixel, and is not soft.
3. Chrome puts the region of an SVG `<mask>` on whole pixels. For a region in units of the bounding box, a second clip in whole user units cuts the shape.

## Change

- `Canvas::soft` has the soft edges of the open clips. `Canvas::is_soft` tells the fill of a shape to use the row buffer.
- `Effect::hard` and `Effect::soft` are the two clips of a mask. `effect::clip_of` rounds an upright clip as Skia.
- An inset shadow with no blur in a round box is a square with a round hole, cut by the round box.
- `effect::fill_box` fills an upright clip with no walk over its edges.

## Result

Pixels that differ from Chrome 159 at 1280x800:

| Page | Before | After |
| --- | --- | --- |
| go.dev | 421 | 52 |
| react.dev | 239 | 33 |
| nodejs.org | 1,631 | 1,541 |
| lobste.rs | 11 | 11 |

Instructions to draw one frame, in millions, two runs (A main, B this change):

| Page | A | B |
| --- | --- | --- |
| nodejs.org | 537.7, 549.1 | 544.5, 547.3 |
| react.dev | 304.0, 306.1 | 306.7, 308.3 |
| go.dev | 39.5, 41.9 | 53.7, 40.0 |
| vuejs.org | 41.8, 42.8 | 42.6, 41.5 |
| lobste.rs | 46.3, 47.2 | 48.5, 46.7 |

The 53.7 of go.dev came one time. Hypothesis: noise of the page. No cost row covers painting.
The first version cost 11.7% more on nodejs.org, because it filled the box of each mask as a polygon. `fill_box` removed that.

## Not done

- A region in `userSpaceOnUse` units that cuts through its shape: a few pixels are up to 4 levels off.
- Rings and ellipses that a tile cuts in an inset shadow.
