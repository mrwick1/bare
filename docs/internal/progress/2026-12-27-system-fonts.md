# Pages have the fonts and the pixels of Chrome

2026-12-27. Branch `feat/system-fonts`.

## What changed

- A program asks `fontconfig` for the fonts of the machine, with the questions that Chrome asks (`crates/os/src/fontconfig.rs`, `crates/bare/src/sysfonts.rs`). The library is opened at run time. With no library, or with `BARE_FONTS=builtin`, the built-in faces stay. Tests use the built-in faces.
- The initial `font-family` is `"Times New Roman"`, and `getComputedStyle` says so.
- Letter widths have 1/256 of a shaper unit. Kerning crosses inline boxes. The font size is cut as Skia cuts it. Synthetic bold is a stroke.
- Color emoji come from the color font of the machine.
- Gradients have the dither of Chrome. A gradient that repeats has the dither of one tile.
- `filter: blur()` and `backdrop-filter: blur()` give the bytes of Skia.
- Shared space in flex, grid, tables and centered boxes has the 1/64 px steps of Chrome.
- One copy of a background picture shows the same part of the picture as Chrome.

## Check

29 pages, 1280x900, Bare against Chrome 159 with its real fonts, on one machine. "Any" is the part of the pixels that differ at all. "Clear" is the part with a difference that can be seen.

| | Any | Clear |
| --- | --- | --- |
| Before the last six changes | 6.05% | 1.30% |
| Now | 3.66% | 0.30% |

danluu.com and motherfuckingwebsite.com have no different pixel. The live pages change, so these numbers are a sample.

## Cost

`cost_matrix.sh`, 51 rows, `main` at `0401de7d4` against this branch. Mean change +0.07% (glibc). Rows over the rule:

| Row | glibc | jemalloc |
| --- | --- | --- |
| `geometry_load stretch 1` | +1.319% | +1.306% |
| `geometry_load stretch 10` | +1.181% | +1.169% |

These rows are 40 flex rows inside one another. Hypothesis: the shared space of Chrome in each flex line (`font::Parts`).

The matrix does not see the installed fonts, because its programs use the built-in ones. `bare-drive`, one `open` and one screenshot, instructions in user mode, 3 runs, spread under 0.1%:

| Page | Before | After |
| --- | --- | --- |
| One line of text | 37.1 M | 75.6 M |
| Gradients, no text | 112.6 M | 205.9 M |
| danluu.com | 87.8 M | 159.7 M |

- `FcInit` is 31 M of it, once for each process (about 5 ms). It reads 54 files of settings. The next PR keeps its answers in a file.
- Peak memory grows by 4 to 5 MB (34 MB to 39 MB).
- With `BARE_FONTS=builtin` the page with one line costs 40.5 M.

## Limits

- No synthetic italic for emoji. No `font-synthesis`.
- Box shadows, repeated background pictures at sizes with a fraction, and turned boxes still differ from Chrome.
- The answers of `fontconfig` are kept for the life of the process: a font that is installed later shows after a restart.
