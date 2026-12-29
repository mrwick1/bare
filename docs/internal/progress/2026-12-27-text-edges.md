# Kerning at isolated boxes, small capitals of one case, and markers inside

2026-12-27

Text on docs.python.org and w3.org was up to 1.2 px away from Chrome.

## Causes

1. Chrome shapes the text of an inline box alone when its `unicode-bidi` is not `normal`. The style sheet of Chrome isolates `li`, `div`, `p`,
   `bdi` and other elements, and each element with a `dir` attribute. Bare kerned the space before `<li style="display: inline">` with its first letter.
2. `all-small-caps` with `text-transform: lowercase` has letters of one case, so Chrome kerns all of them. Bare kept the case of the source:
   `T` and `a` of `Table` were shaped apart.
3. The triangle of `<summary>` was not cut to 1/64 px, did not start on a whole pixel row, and had another fill than Skia.
4. A box as wide as its content did not count a marker inside it. A floated `<details>` put its text on a second line.
5. A line could break after a marker inside an item with `white-space: nowrap`.

## Change

- `Tree::isolates` says if the text of an inline box is shaped alone. Only an inline box next to text that can be kerned asks for it.
- `CapsKind::AllOf` is `all-small-caps` with a transform to one case.
- `Symbol::ink` and `Symbol::room` cut to 1/64 px. The triangle is a path.
- `inline::inside_room` gives the room of a marker to the intrinsic widths.

## Result

Pixels that differ from Chrome 159 at 1280x800:

| Page | Before | After |
| --- | --- | --- |
| docs.python.org | 2,489 | 323 |
| w3.org css-grid | 1,619 | 212 |

wikipedia, github, react.dev, lobste.rs and danluu.com did not change.

Cost: the 180 `bare-stress run` rows against main f91d22e05, one run per row. The mean change is +0.035% (glibc). No row is over +0.5%. No cost row covers the paint of the triangle.

## Not done

- A marker with a number inside its item is not counted in the intrinsic widths: its number is not known there.
- An empty item with a marker inside has no line. Chrome gives it one.
- `getComputedStyle` gives `normal` for `unicode-bidi` of the isolated elements.
