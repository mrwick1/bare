# Web fonts in layout and paint (Package D, part 2)

Branch `feat/web-fonts-layout`, merged with origin/main `2a92b948`. Design: `docs/internal/design-web-fonts.md`.

## What changed

- `Face` is now a `u16` number. 0 to 6 are the built-in faces. 16 and more name a *chain* of web faces (`crates/layout/src/web.rs`).
- A chain is made for each (font-family list, weight, slope, size, letter-spacing on or off, stretch). The size is in the key because `opsz` follows it.
- `Face::of` and `Metrics::of` read the chain from a registry that the page installs for its thread. A page without web fonts reads one word (`THREADS`) and goes on.
- Width of a word: `FaceTables::unit_width` (kerning and ligatures, with the single spaces next to the word). Per letter: `web::widths`.
- Each letter goes to the first family of the list that has a loaded face, covers the letter (`unicode-range`) and has a glyph. Else it goes to the built-in face of the generic family.
- Metrics: `hhea` or `OS/2` typo (as `ttf-parser` decides), `ascent-override`, `descent-override`, `line-gap-override`, `size-adjust`. The line gap is in the ascent and descent, half above and the rest below.
- Letter-spacing other than 0 turns off `liga` and `clig` (new `FaceTables::new_with`).
- `Layout::font_requests` lists faces that text needs and that are not loaded. `Page` asks for them, builds `FaceTables` on the loader worker under `catch_unwind`, and lays out again when a face loads. The font version is in the page key and in the `keep.rs` key.
- Paint draws from the glyph list of the face, for visible runs only. The mask goes through the same `analytic::fill` and contrast table as built-in glyphs. Variable axes: `wght`, `wdth`, `ital`, `slnt`, `opsz`.
- Synthetic bold and italic follow Chrome 159 (measured): advances stay, the outline gets heavier (Skia: size/32 up to 9 px, size/24 from 36 px) or leans by 1/4.

## Deviations from the brief and the design

1. `Face::Web(n)` is a chain, not an instance. Reason: `Face::of(style)` has about 130 callers and paint has no `Cx`.
2. The registry is a thread-local, not `cx.face`. Each page installs its own before it runs. A child page runs in the turns of its parent, so its scripts read the faces of the parent (known limit).
3. `FontSet` lives in `Page`, not in `Document`.
4. Fallback is per letter inside a run (`web::runs`), not by cutting runs in `inline.rs`. Marks and zero-width letters join the previous run.
5. The cache key of a mask has 9 bits for the face (4 at bit 4, 5 at bit 27), not 12. Main's new 3 bits of text brightness took the room. A page has at most 496 web instances (`web::MAX_INSTANCES`). More fall back to the built-in face.
6. `font-stretch` is read from the picture set (a rare property). `font-variation-settings` and `font-feature-settings` are not read. No `MVAR`.
7. The word-space kerning context exists only inside one text node.
8. `Metrics` has no `gap` field (cost): the gap is folded into ascent and descent.
9. I wrote the code before the tests for the first commits. Later fixes started from a failing test.

## Chrome 159 comparison

Local pages on 127.0.0.1 with the fixture fonts (Lato, Inter variable, Roboto variable with `wdth`, Fira Code variable, a woff and woff2 subset, `unicode-range`, overrides, `size-adjust`). 24 cases, word widths and line heights, and 8 line-break cases: `crates/layout/src/web_chrome_tests.rs` (the Chrome values are in the file, made by a script from Chrome's output). All within 0.5 px, except one case in `KNOWN`:

- `fallback-three` (`font: 20px Caps,AbT,Lato`): the line is 24 px in Bare and 27 px in Chrome. Chrome also counts the metrics of the fallback face that the line uses. Not done.

Chrome facts that I measured: synthetic bold and italic do not change advances. Overrides are percent of the font size. `size-adjust` scales the metrics. Chrome kerns the space (Lato `' A'`).
`sans-serif` and `monospace` in this Chrome are system fonts, so cases that fall back to them are not compared.

Screenshots (Chrome | Bare), same pages: `~/.cache/d4chrome/vis-chrome.png` | `~/.cache/d4chrome/bare-shots/vis/vis.png`, and `~/.cache/d4chrome/cases-chrome.png` | `~/.cache/d4chrome/bare-shots/cases/cases.png`. Bold, italic, Inter weights, condensed Roboto and letter-spacing look the same. The lower part of the Chrome cases page is a wrapping probe that needs `document.fonts` (step 5).
A bug found by the screenshot: the instance cache ignored the synthetic flags, so bold on a page with regular text before it stayed regular. Fixed (test `bold_and_regular_on_one_page_each_keep_their_own_look`).

## Cost

Machine: this box (16 threads), glibc and jemalloc, `tools/js/cost_matrix.sh -j3 -g 'bare-stress run|browser_load|style_load'`, 204 rows, instruction counts (minimum of 3). Base: origin/main `2a92b948`.

First run (before the work below): 113 of 180 rows over, mean glibc +1.8%, `text-uppercase` +9.7%.

What the callgrind diffs found and I fixed:
- `Face` as a 4-byte enum with a payload: now a `u16` number.
- `Metrics::gap` and the compare of it: removed.
- Per-letter web test in `text-transform`: the loops call `built_width_of`; the web path is `#[cold]`.
- `Metrics::new` not inlined: `#[inline(always)]`, web part `#[cold]`.
- The check for web in `Face::of`: reads `font-family` once, tests a keyword first, then one atomic word.
- `Pieces` space width from the table, not from `Face::space`.

Last run on the head: mean glibc **+0.17%**. 53 of 204 rows are over +0.5% under both allocators: 49 between +0.5% and +1%, 3 between +1% and +2%, 1 above (+2.45%). The worst rows:

| row | glibc |
| --- | --- |
| inline-pre-lines 200000 | +2.45% |
| inline-pre-lines 20000 | +1.94% |
| inline-many-spans 200000 / 20000 | +1.11% / +1.10% |
| inline-breaks 200000 | +0.97% |
| inline-block-in-inline 20000 | +0.96% |
| position-relative-spans 20000 | +0.93% |

Cause, from callgrind on `inline-pre-lines 20000`: one function has 540,000 more instructions, 27 for each line. All other functions are equal. The branch in `Metrics::of` is not the cause: a test of the web flag before any read of the style gave the same rows. A fix PR follows. These rows go to `cost-debt.md` (the owner's session copies them).

## Memory and instructions of one page with two web fonts

`bare-drive`, release, whole process, `~/.cache/d4chrome/site/two.html` (Lato and Inter variable, two paragraphs). The blocked page is the same page with 404 for both files, so text uses the fallback.

| | instructions | peak RSS |
| --- | --- | --- |
| fonts blocked (fallback) | 29.36 M | 24.7 MB |
| fonts loaded | 44.01 M | 26.7 to 27.1 MB |

Two runs each, spread under 0.02% for instructions. The difference includes the font download from localhost, parse, `FaceTables`, the second layout and the glyph rasters. `FaceTables` for several weights of one file share the file (`Arc<[u8]>`).

## Tests

- New: `web_tests` (11), `keep_fonts_tests`, `web_chrome_tests` (3 tests, 24 + 8 cases), `crates/paint/tests/web_fonts.rs` (2), `web_fonts_synthetic.rs` (3), `crates/bare/src/fonts_page_tests.rs` (3). `bare-stress fuzz font` has the new seeds and builds `FaceTables`: 400,000 inputs, seed 7, 72 s, 0 failures, slowest 447 ms.
- Widths in older tests changed by 1/64 px after the merge (main rounds to `LayoutUnit`): tolerance 0.02.
- `t` and `cargo check --all-targets` for layout, css, paint, bare and stress pass.

## Found in review and fixed

- A script read the old size of a text after its face loaded: the key of the shared layout had no version of the faces. Now `SharedKey` has it.
- Pages on one thread (the tabs of a window, the wrapper of a frame) read the faces of the page that made the last frame. Now `Page::browser` installs the faces of its own page.
- A painter kept the glyph masks when the face set was made again. The instance numbers start again then, so a heavy text could be drawn with light glyphs. Now `Glyphs::web_faces` drops the masks of another set.
- Each new rule set raised the version, also with no web font: a full layout for each new sheet. Now a rule set with the same faces changes nothing.
- The wrapper of a frame lives for one call and started a download in each call. Now it starts none, so text in a frame that a driver reads has the fallback widths.

## Not tested

- The pixels of web fonts in a real window with tabs.

- iframes and shadow trees with their own `@font-face` sets.
- RTL widths in a web face, vertical text, `font-variation-settings`.
- Real network fonts (only localhost), `MVAR`.
- Windows and macOS builds.
- The cost rows of the whole matrix (only layout, style and browser rows).
- `cargo test` of whole crates (only the tests of the changed files).
