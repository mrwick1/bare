# The corners of round borders

2026-12-27

Two things in the pixels of round corners now follow Chrome.

- A background under a see-through border: Chrome draws both in one layer and cuts the layer with the round edge. Bare cut the two with the right mask, but rounded the colors as for things that are drawn one by one. The new item `PushEdge` marks this clip, and its pixels use the rounding of a layer (`Rim::Layer`).
- A corner of a border of 1 px that lies on the edge of a raster tile (each 254 px): Chrome draws it once for each tile, with lines that are cut at the edge of the tile. `round::thin` makes the same lines.

## Measurements

Pixels that differ from Chrome 159:

| Page | Before | After |
| --- | ---: | ---: |
| getbootstrap.com album | 100 | 52 |
| lobste.rs | 50 | 34 |
| lab `cards` (66 boxes) | 366 | 24 |
| lab `tagreal` (20 tags) | 14 | 2 |

Instructions for each frame, against main after #1563 (3 runs, the smallest):

| Page | Before | After |
| --- | ---: | ---: |
| lab `posmany` | 140.23 M | 140.28 M (+0.0%) |
| lab `icons` | 269.69 M | 270.17 M (+0.2%) |
| lab `cards` | 28.60 M | 28.66 M (+0.2%) |
| lab `taginl` (220 tags) | 46.75 M | 47.20 M (+1.0%) |

No cost row covers these paths.

## What was tried and left out

- The lines of each corner in the numbers of its tile at every place: taginl was 13.5% slower, and the pages had the same count of different pixels. Now only a corner on the edge of a tile takes that path.
- The curves of filled corners in the numbers of the tile: lobste.rs went from 34 to 59 pixels and Bootstrap from 100 to 104. The idea was wrong.

## What is left

- One pixel at the bottom left of a small tag differs by 2 at some places on the page.
- The fixed button of Bootstrap: Chrome draws a fixed box on a surface of its own.
