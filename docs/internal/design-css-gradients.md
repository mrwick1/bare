# CSS gradients

Status: built (2026-12-22). Issue #1210. Numbers: [progress/2026-12-22-css-gradients.md](progress/2026-12-22-css-gradients.md).

## Scope

In scope: `linear-gradient`, `radial-gradient`, `conic-gradient` and their `repeating-` forms, as `background-image` and in the `background` shorthand. Parse, computed style, `getComputedStyle`, paint.

Out of scope (each stays as it is today):

- `mask-image` with a gradient. It stays `none`.
- `image-set()`, `-webkit-` prefixed gradients and `-webkit-gradient()`. They stay `none`.
- More than one background layer. Only the first layer is used.
- `in <color space>`. We accept it and mix in sRGB.
- `min()`, `max()` or `clamp()` in a stop position. The gradient stays `none`.

## Data path today

1. `css/src/values.rs`: `Parts::read` gives `picture_function` each unknown function. It skips the arguments of a gradient and returns `Part::Gradient`. `image()` and `layer_shorthand` turn that into `Keyword::None`.
2. A declaration is 8 bytes of `Value`. A list value is `Value::Grid(i)`, an index into `Side::grids`. `box-shadow` works this way.
3. `css/src/cascade.rs`: picture properties are not in the core slots. `picture_pass` runs only for an element that has one. It reads `var()`, calls `resolve`, and interns the 15 values as one set. A style holds the set number (`u32`).
4. `resolve` turns a `Value::Grid` into a computed list in `Styles::grids`, and makes the units pixels. Equal lists are stored once.
5. `paint/src/display.rs`: `decor` fills the color, then `background_image` reads `Value::Number(url id)`. It pushes a `Layer` (bitmap, tile, origin, repeat).
6. `paint/src/layer.rs`: `Scaled` scales the bitmap once. `draw_layer` blits it.

## Options

### A. Rasterize to a bitmap

Make a bitmap of one tile and use the `Layer` path.

- Paint code is small.
- Memory is 4 bytes for each pixel: 8 MiB for one 1920x1080 background. A long page can pass `MAX_TILE` (16 MiB) and then draws nothing.
- Time is one pass to make the bitmap and one pass to blit it. A resize makes it again.

### B. Color table (lookup)

Keep a table of 256 to 1024 colors for each gradient. Compute `t` for each pixel and read the table.

- 1 to 4 KiB for each gradient.
- A hard stop moves to the nearest table entry. On a 2,000 px line the error is up to 2 px. Stripes look uneven.

### C. Evaluate the stops while drawing (chosen)

Keep only the resolved stops. For each pixel compute `t`, find the stop segment, and mix.

- No pixel memory and no table.
- Hard stops are exact.
- The segment of the last pixel is kept. `t` changes slowly, so most pixels test one segment. A jump uses a binary search: O(log n).
- A linear gradient along y has one color for each row: a plain `fill`, the same cost as `background-color`.
- A linear gradient along x has equal rows: compute one row, copy it to the others (opaque colors only).

C uses the least memory and has no size limit. A is rejected for memory. B is rejected for hard stops.

## Data structures

### Parsed and computed: `Grid::Gradient(Box<Gradient>)`

`Value` stays 8 bytes. `Pictures`, `ComputedStyle` and `Item` do not grow. The box keeps `Grid` at its size; a test checks this.

```
Gradient { kind, repeating: bool, stops: Vec<Stop> }
kind: Linear { angle | to-corner }
    | Radial { circle, size: keyword | radii, at: x, y }
    | Conic  { from: deg, at: x, y }
Stop { at: Linear, color: Option<Color>, auto: bool, hint: bool }
```

- `at` is the existing `calc::Linear` (32 bytes). It holds every unit. The computed form holds only pixels and percent. So `calc()` in a position needs no side index and no rebasing.
- Conic positions are percent of a turn.
- `color: None` is `currentcolor`. Paint resolves it, as for `box-shadow`.
- A stop with two positions becomes two stops.
- A new parser module `css/src/gradient.rs` reads the text of the function. `picture_function` calls it and returns `Part::Gradient(index)`. A gradient that we cannot read stays `none`, as today.

`var()` needs no new code: `read_var` already moves `Side::grids` entries.

### Paint

```
DisplayList::gradients: Vec<Paint>   // one for each painted box: geometry, shape for round corners, range in `ramp`
DisplayList::ramp: Vec<(f32, [f32; 4])>   // position in t, premultiplied color
Item::Gradient { r, at: u32 }
```

The two lists are arenas. They keep their capacity between frames, like `points` and `text`.

- Colors mix premultiplied, as CSS says.
- Each pixel takes the color at its center.
- `background-size`, `-position` and `-repeat` use `layer::geometry`. A gradient has no natural size, so `auto` is the size of the positioning area.
- Round corners are cut with `Shape`. The image path does not do this yet; gradients need it for buttons and cards.
- The gradient of the root (or of `body` when the root has no background) covers the whole canvas. Its positioning area is the box of that element. Without this, `body { background: linear-gradient(...) }` stops at the body box. Images keep their behavior.

## Cost

Page with no gradient:

- Parse, cascade and layout: no change. The new code runs only after a gradient function name.
- Paint: one more arm in the `match` on the value of `background-image`, and only for a style with a picture set.
- Memory: two empty `Vec`s in `DisplayList`.

Page with gradients:

| Item                        | Cost                                                                   |
| --------------------------- | ---------------------------------------------------------------------- |
| Parsed gradient             | about 48 bytes + 40 bytes for each stop                                |
| Computed gradient           | the same, once for each distinct list                                  |
| Painted box                 | about 100 bytes + 20 bytes for each stop, reused between frames        |
| Pixel memory                | 0 (option C), or one row for a gradient along x                        |
| Time, along y               | one `fill` for each row                                                |
| Time, along x               | one row, then copies                                                   |
| Time, angled, radial, conic | O(pixels). Radial adds a square root, conic an arctangent (polynomial) |

The byte counts are estimates from the field types. Step 2 checks the sizes with `size_of`.

## Found during the build

- Two cascades can give one picture set number to two different lists. `Styles::change` then said `Same`, so a `:hover` that changed only a gradient was not drawn again. `box-shadow` had the same fault. `differ` now compares the lists too.
- A color hint becomes seven entries of the ramp. The drawing loop then mixes two colors in a straight line only.
- Option C alone took 15 to 51 ms for a 1920x1080 box that is not along x or y. These gradients now read a strip of colors along `t`, four for each device pixel, made for each draw (at most 256 KiB). A hard stop moves less than a quarter of a pixel. Gradients along x or y still take each pixel from the stops.

## The numbers of Chrome (2026-12-27)

- Chrome dithers each gradient with a cell of 8x8. The cell starts again at each raster tile of 254 px (256 px with a border of 1).
- The matrix of a linear gradient is `pts_to_unit_matrix` of Skia, in 32-bit floats. A hard stop through the center of a pixel depends on the last bit.
- When the painted box is larger than one tile of the gradient, Chrome draws one tile as a picture and repeats it. The cell then starts at the corner of the tile, and a translucent tile is rounded to 8 bits before it goes on the page. A translucent border is enough for this: the box is painted under the border, and the tile has the size of the padding box.
- Chrome does not paint a background under a side of the border that is opaque and not dotted or dashed.
