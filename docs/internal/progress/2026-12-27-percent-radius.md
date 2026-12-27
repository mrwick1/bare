# Round corners in percent

2026-12-27

A circle with `border-radius: 50%` and a size like 40.5 px had an edge up to 94 levels away from Chrome.

## Cause

Chrome takes a percentage of the exact size of the box. Bare first moved the edges of the box to whole pixels, and then took the percentage of that size.
The radius was up to half a pixel wrong.

## Change

`radii` gets the fragment of the box and takes a percentage of its exact size. The corners still go on the box with whole edges, as in Chrome.

## Result

A test page of circles and ellipses with fractional sizes went from 2,969 different pixels to 26 (Chrome 159).

The public pages that were compared (lobste.rs, nodejs.org, tailwindcss.com, github.com, ui.shadcn.com, web.dev) did not change.
No cost row covers painting, and no cost was measured. The change adds two comparisons for each box with round corners.
