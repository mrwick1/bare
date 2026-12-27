# The corners of a round picture

2026-12-27

The edge pixels of an `<img>` with `border-radius` were 1 or 2 levels away from Chrome. Bare used one formula for each picture under a round
clip: images, SVG images and background pictures. That formula is right only for a picture that a transform moves by a part of a pixel.

## Change

- An `<img>` that covers a corner is drawn on clear pixels there. The picture, the curve and the page then mix once, as in Chrome. This also holds
  for an `<img>` in a round box with `overflow: hidden`.
- An SVG image and a `background-image` use the plain rule of all other shapes.
- The file type, the size and the scale of the picture make no difference in Chrome. Test pages with 12 kinds of files and 12 ways to place them
  confirm this.

## Result

Pixels that differ from Chrome 159 at 1280x800:

| Page | Before | After |
| --- | --- | --- |
| lobste.rs | 34 | 10 |
| github.com/torvalds/linux | 7,229 | 7,117 |

Paint cost per frame, lowest of 3 runs, against main after #1568: lobste.rs -3.5%, github.com -1.5%. The same page gives up to 5% more or less from one
comparison to the next, so this shows no change.

No cost row covers painting.

## Not done

- A round `<img>` in a round box that clips: Chrome multiplies the two curves and mixes once. Bare mixes two times (1 level away).
- A second see-through picture over the first one in the same round box.
- BMP files: Bare does not show them.
