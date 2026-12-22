# HiDPI step 2: draw the display list at a device scale

Design: [design-hidpi.md](../design-hidpi.md). Tracker: [daily-browser.md](../daily-browser.md), M1.

## Change

- `Painter::set_scale(s)` sets the device pixels for each CSS pixel. The display list stays in CSS pixels.
- `items` maps each item to device pixels: boxes, round shapes and radii, stroke and polygon points, text position and size, letter and word spacing, `background-image` tiles, blur sigma, scrollbar width, scroll and sticky offsets, and the move of a turned box.
- The scroll offset passed through `items` is in device pixels now. At scale 1 nothing changes.
- `items` has two forms (`items_at::<SCALED>`). At scale 1 the scale is the constant 1, so the map folds away. The first build without this split cost +0.71% on `sticky_load 100 100`.

## Tests

`crates/paint/tests/device_scale.rs`, 5 tests: a box at scale 1, 2 and 1.5 (each edge rounds once), text at scale 2 is twice as tall, a box turned by 90 degrees at scale 2 has 4 times the pixels. Existing tests that pass: `paint` (37), `transform_turns` (13), `transform_smooth` (12), `scroll` (6).

## Cost rows

Machine: archMachine. Base: `origin/main` 7ee964ca. Rows: `scroll_load|sticky_load|refresh_load` (the rows that paint), 3 runs each, `tools/js/cost_matrix.sh -j4 -a`.

| Row                     |           Base |            New |  Change |
| ----------------------- | -------------: | -------------: | ------: |
| `scroll_load 10000 300` | 13,299,395,780 | 13,299,455,260 | +0.000% |
| `scroll_load 1000 300`  |  3,454,793,554 |  3,455,306,464 | +0.015% |
| `sticky_load 100 100`   |     65,919,696 |     65,971,462 | +0.079% |

No row is over the rule. `refresh_load` has no row in `cost_rows.txt`.

## Not tested

- The text of a form field at a scale other than 1: step 3 gives the field closure the scale.
- The shell overlay (command line, hints) at a scale other than 1.
- A real window: step 3 wires the window scale.
