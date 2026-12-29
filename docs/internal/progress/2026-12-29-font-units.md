# A web font restyles only what reads it

The size of `ex`, `ch` and `lh` comes from the font of an element. When a web font arrived, every style of the page was made again, because any of them could read one of these units. Few do.

Now the cascade notes which styles read such a unit. When the fonts of the page change, only the elements with those styles are roots of the restyle. A page with
no such unit restyles nothing. The layout still runs, as before: the text has another width.

A change of the `type` of a `<button>` also restyled the page, because `:default` can match another button then. Now it restyles the form of the button, or
the button alone when it has no form.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. `open` and a screenshot, 3 runs each by turns. Base: main aebf85f78.

| Site | whole-page restyles | M instructions in them |
|---|---|---|
| notion.com | 10, 10, 10 → 2, 2, 6 | 2,640, 2,484, 2,484 → 582, 584, 1,361 |
| stripe.com | 8, 8, 8 → 6, 6, 6 | 1,254, 1,256, 1,251 → 838, 838, 838 |
| theverge.com | 13, 16, 17 → 13, 9, 10 | 1,941, 2,464, 2,667 → 1,894, 1,184, 1,420 |

The whole load of these sites is 26 to 65 G instructions, and it changes by more than this gain from run to run. The gain in the total is not visible.

Pictures of 8 sites: notion.com, github.com, a Wikipedia article, react.dev, theverge.com and tailwindcss.com are equal in every pixel. stripe.com differs in 6,484 pixels, and
two runs of main in 6,265. airbnb.com differs in 1,010,795 and two runs of main in 464,075: it shows other homes each time.

Cost rows (30 rows of the style and layout groups, base a572c2c83): 8 are over the rule, under both allocators. `boxes-display-none` +0.8%, `flex-freeze-many` +0.7 to +0.9%, `grid-explicit-rows`
+0.6%, `table-percent-columns` +0.7%, each at two sizes. About 120 instructions for each new style. Hypothesis: the check if a style read a unit.

## Tests

`font_change_tests.rs` compares the restyle after a font change with a style of the whole page. 463 tests of `bare-css` and 151 tests of the computed styles and the fonts passed.
