# Web fonts: the shaping method (S2)

Task for step 4 of `design-web-fonts.md`. The owner chose full text shaping (S2). He asked for the least memory and the best performance. This entry compares the ways to build S2. No engine code changed.

## Result

- Use `harfrust`, not `rustybuzz`.
- Add a direct table path for Latin words. Send every other word to `harfrust`.
- Cache only the words that the table path cannot do. Cache the width, not the glyphs.
- Measure widths in layout. Shape glyphs at paint.
- Share the compiled face tables in the process.

## Setup

- Machine: AMD Ryzen 9 5900HX, 16 threads, shared and loaded. Linux 7.3.
- Counter: `sudo -n perf stat -e instructions:u`, target run as the own user with `setpriv`. 3 runs for each cell. Largest spread of any cell: 0.36 M instructions. Instruction counts hold under load. No wall time is given.
- Harness: a standalone crate in `~/.cache/fontshape/h` (not in the repo). `harfrust` 0.16.2, `rustybuzz` 0.20.1, `ttf-parser` 0.25, `read-fonts` 0.47. Cache hash: `FxHasher`. Release profile: opt-level 3, no LTO.
- Fonts (all OFL, from the `google/fonts` repository): Inter (variable), Roboto (variable `wdth,wght`), Lato (static), Source Serif 4 (variable), EB Garamond (variable), Fira Code (variable, many ligatures), Open Sans (variable).
- Texts: `wiki` is the English Wikipedia article "World War II": 12,879 words, 3,545 distinct, 170 paragraphs. `app` is the text of the Hacker News front page and GitHub trending: 2,758 words, 1,962 distinct, 1,678 lines. Accuracy only: French, German and Polish Wikipedia text.
- Layout means: take each word of the text, get its width, sum it. Cold is the first pass with an empty cache. Warm is the second pass. Cold does not include setup.
- Methods:
  - `none`: advances only (S1, no kerning). The floor.
  - `rb`: rustybuzz, one `ShapePlan` for each face, word cache.
  - `rbnp`: rustybuzz, `rustybuzz::shape` for each word. This is what `shape.rs` does today. It builds a plan on every call.
  - `hr`: harfrust, one plan for each face, word cache.
  - `fast`: table path (matrix of all pairs, compiled at setup), cache for all words.
  - `fastnc`: matrix, no cache for fast words. The cache holds only the slow words.
  - `fastrows`: lazy pair rows, no cache for fast words. The cache holds only the slow words.
  - `hrrun`: harfrust on each whole paragraph, no cache.

## Setup cost for each face (M instructions)

| font | none | rb | hr | fast (matrix) | fastrows |
|---|---|---|---|---|---|
| Inter | 1.0 | 0.5 | 1.0 | 63.2 | 6.9 |
| Roboto | 0.3 | 0.2 | 0.3 | 36.4 | 0.8 |
| Lato | 1.3 | 0.3 | 1.3 | 55.4 | 2.2 |
| Source Serif 4 | 0.2 | 0.3 | 0.2 | 51.1 | 1.6 |
| EB Garamond | 0.5 | 0.3 | 0.5 | 48.6 | 1.8 |
| Fira Code | 1.5 | 0.6 | 1.5 | 21.4 | 17.3 |
| Open Sans | 0.1 | 0.2 | 0.1 | 5.5 | 0.5 |

The `none`, `rb` and `hr` columns are the face open, one plan and the first word. The matrix compile shapes or reads every pair. The lazy rows read nothing at setup except the analysis of the GSUB and GPOS rules.

## Layout, cold / warm (M instructions)

`wiki` (12,879 words):

| font | none | rb | rbnp | hr | fast | fastnc | fastrows | hrrun |
|---|---|---|---|---|---|---|---|---|
| Inter | 11.5 / 10.8 | 254.5 / 3.0 | 531.4 / 2.7 | 53.8 / 2.7 | 14.8 / 2.7 | 13.9 / 4.9 | 18.7 / 5.3 | 138.3 / 137.5 |
| Roboto | 15.2 / 14.5 | 147.9 / 3.0 | 337.9 / 3.0 | 36.5 / 3.0 | 9.1 / 3.0 | 9.3 / 7.5 | 14.0 / 8.1 | 56.3 / 55.5 |
| Lato | 15.2 / 14.5 | 175.6 / 3.0 | 355.0 / 3.0 | 45.1 / 3.0 | 18.5 / 3.0 | 26.8 / 17.5 | 32.5 / 18.4 | 72.1 / 71.4 |
| Source Serif 4 | 15.2 / 14.5 | 174.2 / 3.0 | 359.3 / 3.0 | 41.6 / 3.0 | 9.9 / 3.0 | 10.3 / 7.7 | 15.5 / 8.4 | 65.9 / 65.1 |
| EB Garamond | 11.5 / 10.8 | 102.7 / 2.7 | 317.8 / 2.7 | 41.9 / 2.7 | 9.9 / 2.7 | 9.8 / 5.9 | 13.8 / 6.3 | 82.9 / 82.1 |
| Fira Code | 11.5 / 10.8 | 64.0 / 2.7 | 280.8 / 2.7 | 36.7 / 2.7 | 30.7 / 2.7 | 31.6 / 4.5 | 35.0 / 4.7 | 78.2 / 77.5 |
| Open Sans | 11.5 / 10.8 | 70.5 / 2.7 | 234.8 / 2.7 | 19.1 / 2.7 | 7.8 / 2.7 | 7.6 / 5.8 | 10.7 / 6.3 | 25.4 / 24.7 |

`app` (2,758 words):

| font | none | rb | rbnp | hr | fast | fastnc | fastrows | hrrun |
|---|---|---|---|---|---|---|---|---|
| Inter | 2.4 / 2.4 | 116.2 / 0.5 | 269.6 / 0.5 | 23.9 / 0.5 | 5.6 / 0.5 | 4.4 / 1.0 | 10.8 / 1.1 | 31.5 / 31.4 |
| Roboto | 2.7 / 2.7 | 63.1 / 0.6 | 172.2 / 0.6 | 15.6 / 0.6 | 3.1 / 0.6 | 1.8 / 1.3 | 7.1 / 1.4 | 14.2 / 14.1 |
| Lato | 2.7 / 2.7 | 73.0 / 0.6 | 175.9 / 0.6 | 20.2 / 0.6 | 5.9 / 0.6 | 5.3 / 2.8 | 12.0 / 2.9 | 19.0 / 18.9 |
| Source Serif 4 | 2.7 / 2.7 | 73.2 / 0.6 | 179.6 / 0.6 | 17.6 / 0.6 | 3.4 / 0.6 | 2.1 / 1.4 | 8.0 / 1.5 | 16.3 / 16.2 |
| EB Garamond | 2.4 / 2.3 | 47.3 / 0.5 | 166.2 / 0.5 | 18.8 / 0.5 | 4.4 / 0.5 | 3.3 / 1.2 | 8.2 / 1.3 | 20.1 / 20.0 |
| Fira Code | 2.4 / 2.4 | 27.9 / 0.5 | 147.8 / 0.5 | 16.6 / 0.5 | 12.1 / 0.5 | 11.7 / 1.0 | 16.2 / 1.0 | 17.8 / 17.8 |
| Open Sans | 2.4 / 2.4 | 32.3 / 0.5 | 123.1 / 0.5 | 8.7 / 0.5 | 2.9 / 0.5 | 1.6 / 1.2 | 5.2 / 1.3 | 7.3 / 7.2 |

First page with one face, `wiki`, setup plus cold layout (M): Inter hr 54.8, fastrows 25.6, matrix 77, rb 255. Roboto hr 36.8, fastrows 14.8. Lato hr 46.4, fastrows 34.7. Fira Code hr 38.2, fastrows 52.3.

Reading the tables:

- `rbnp` (today's `shape.rs` call, applied to words) costs 2 times `rb`. The plan build is the reason.
- `rb` is 3 to 5 times slower than `hr` on cold layout. The cause is not found (hypothesis).
- The matrix compile (`fast`) costs 5 to 63 M for each face. A page that lays out a face once never gets that back. It stays in the table as a measured and rejected option.
- `fastrows` has a small setup (0.5 to 17 M). Warm layout costs about 2 times `hr` (5 M against 2.7 M on Inter), because fast words are not cached. Cold layout is 1.4 to 2.9 times cheaper than `hr` on the six Latin fonts (Lato 1.4, Inter 2.9).
- `hrrun` (exact whole-run shaping with no cache) costs 8 to 50 times a cached warm layout. A relayout after a font load makes this cost matter. Rejected as the main path.
- Fira Code is the case where the table path loses. 65 % of its words leave the table path, so the table is overhead.

## Hash

`FxHasher` in place of SipHash for the word cache cuts the warm lookup by about 40 % (Inter, `hr` warm: 4.3 M to 2.6 M). The first layout of the harness used SipHash. All tables above use `FxHasher`. `glyphs.rs` already has an `Fx` hasher to copy.

## Accuracy

Reference: `hb-shape` from HarfBuzz 12.3.2 (`libharfbuzz-bin`). Unit: font units.

- `harfrust` equals `hb-shape` on every distinct word: 7 fonts, `wiki` and `app`, plus `wght=700` for Inter, Roboto and Source Serif. Difference 0 in every case.
- `rustybuzz` equals `harfrust` at the default instance for all 7 fonts and both texts. At `wght=700` it differs on Inter (137 occurrences, 86 distinct words, up to 24 units of 2048) and Roboto (486 occurrences, 88 distinct words, up to 7 units of 2048). In those words `harfrust` equals `hb-shape`. Source Serif has no difference. Cause: variable GPOS values (hypothesis).
- The table path and the lazy rows equal `harfrust` on the same word alone. Difference 0 in all 62 checks: 7 fonts, `wiki`, `app`, French and German, plus 3 variable fonts at `wght=700`.
- Share of distinct `wiki` words on the table path: Inter 3237 of 3545, Roboto 3463, Lato 3087, Source Serif 3419, EB Garamond 3255, Open Sans 3436, Fira Code 1143.
- Space kerning. Roboto, Lato and Source Serif kern the space. The sum of word widths then differs from the width of the whole paragraph in 93, 154 and 123 of 170 `wiki` paragraphs. The worst case is 27.8 px at 16 px (Lato). A unit of "word plus the neighbouring single spaces" gives 0 of 170 differences on `wiki`, 0 on `app` and 0 on German. Chrome (`CanShapeWordByWord`) and Firefox (`SpaceFeatures`) handle the same case.
- Not zero: Inter at `wght=700`, 1 of 170 `wiki` paragraphs, 37 units (0.29 px at 16 px). The unit is `" (1948–1951) "`. Hypothesis: a contextual rule reaches across a space.
- Not zero: French. Units differ from whole-paragraph shaping in 7 of 135 paragraphs (up to 204 units for Inter). The harness counts U+202F (narrow no-break space) as a normal space. This is an artifact of the harness, not of a method. Not checked after a fix.
- The table path analyses the GSUB rules in closure. A character that a rule can change leaves the set. A ligature rule becomes a forbidden glyph sequence that is tested for each word. A word with a character outside the set, or a forbidden sequence, goes to `harfrust`. The set holds about 300 to 330 characters (ASCII, U+00A0 to U+017F without U+00AD, a few punctuation marks).
- Set size, characters dropped, forbidden sequences (lazy compile, `app` text): Inter 307 / 23 / 0, Roboto 331 / 0 / 4, Lato 331 / 0 / 61, Source Serif 323 / 2 / 9, EB Garamond 321 / 10 / 23, Fira Code 301 / 29 / 0, Open Sans 331 / 0 / 5. Dropped characters: Inter `()*+-:<=>@[]x{}~±×÷–—•−`, EB Garamond the digits, Source Serif `·ï`, Fira Code `!#$%&*+-./:;<=>?[\]^_ijlwx{|~`.
- A matrix for a non-default variable instance costs 560 to 660 M instructions to compile. Rejected. The lazy rows read the pair value of the instance when a pair first appears.

## Memory

From the counting allocator (`count` build). Width-only entries.

- Word cache, Inter `wiki`, all 3,545 words: about 130 KB, about 37 bytes for each entry plus the string. A glyph store for the same words: about 373 KB.
- Word cache, Inter `wiki`, slow words only (308): 17.9 KB.
- Lazy pair rows, `app`: 43.5 KB.
- Heap after the first word, for each face: `rb` 25 to 264 KB, `hr` 13 to 186 KB. Inter: `hr` 115 KB, `rb` 82 KB. Fira Code is the largest.
- The matrix: 12 to 39 KB kept, about 330 KB at the peak of the compile (an n by n `i16` matrix).
- Roboto, Lato and Source Serif have 3,623 entries (space units) in place of 3,545.

Peak memory of a whole run was not measured for each method. The numbers above are heap totals from the allocator.

## Binary size

Stripped, size profile, one `main` that shapes one word:

| build | size |
|---|---|
| no shaper | 346 KB |
| `rustybuzz` | 1,126 KB (+780 KB) |
| `harfrust` | 1,582 KB (+1,236 KB) |

`harfrust` in place of `rustybuzz` adds 456 KB. The table path adds about 35 KB (symbol sizes in an opt3 build: `compile` 30 KB, `lookups_of` 2.5 KB, `width_g` 1 KB). Bare's release profile has `strip = true` only. These numbers come from a different profile, so the delta is the reliable part.

## Other engines (read from source)

- Chrome. `NGShapeCache`: words up to 30 characters, 2048 entries, cleared when full. `FontFallbackList::ComputeCanShapeWordByWord` turns word shaping off when the font kerns or ligates a space. Whether LayoutNG shapes whole runs on the main path is not verified (hypothesis).
- Firefox. `gfxShapedWord` for each font: words up to 32 characters, 10,000 entries, a 60 s expiry timer. `gfxFontEntry::SpaceFeatures` marks a face that kerns the space.
- cosmic-text 0.19: `harfrust`, a cache of shape plans, an optional run cache with age eviction.
- parley 0.14: `harfrust`, whole runs. No word cache found in `shape/mod.rs`.
- WebKit: the source could not be fetched. Not checked.

## State of the crates

- `rustybuzz` 0.20.1: last release 2024-11-12. The repository `harfbuzz/rustybuzz` is archived.
- `harfrust` 0.16.2: released 2026-11-27, repository active. About 39.5 M downloads. Ports HarfBuzz 15.2. `#![forbid(unsafe_code)]`. It uses `read-fonts` in place of `ttf-parser`. Dependencies: `bitflags`, `bytemuck`, `read-fonts`, `smallvec`, `yoke`. `cosmic-text` and `parley` use it.
- `read-fonts` safety is not verified (hypothesis: it has no unsafe on the parse path).

## Not tested

- No Bare engine code. All numbers come from the standalone harness, not from a layout inside Bare.
- No wall time. No peak RSS of the whole process. No Windows run.
- No Arabic, Indic or CJK text. The table path is for Latin only. Other scripts go to `harfrust`. Malayalam through `harfrust` was not measured.
- The gate threshold below is a guess.
- Fira Code is the only face that fails the gate. Whether a real web font behaves like it is unknown.
- Fonts on real pages (Google Fonts subsets, WOFF 2) were not used. Static and variable TTF only.
- WebKit.
- Gate threshold: use the table when the face drops at most 2 ASCII letters from the set. Inter drops 1 (`x`). Fira Code drops 5 (`ijlwx`). The value is a hypothesis. It comes from 7 fonts.

## Noticed, not fixed

- `crates/layout/src/shape.rs` calls `rustybuzz::shape` with no plan. Each call builds a plan. A plan for each face halves the cost (`rbnp` against `rb`).
- `rustybuzz` is archived.
- `ab_glyph` (`ttf-parser`) and `harfrust` (`read-fonts`) would be two font parsers in one binary.
