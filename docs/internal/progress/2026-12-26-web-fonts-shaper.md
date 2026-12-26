# Web fonts: the shaper (build step 4, first half)

Branch `feat/web-fonts-shaper`, from `c74a5e11` (main). Library code with tests. Nothing calls it from page text yet: there is no `Face::Web`, and `inline.rs`, `text.rs` and `block.rs` are unchanged. Design: [design-web-fonts.md](../design-web-fonts.md), "Shaping: S2". Method: [2026-12-26-font-shaping-method.md](2026-12-26-font-shaping-method.md).

## What changed

1. `crates/layout/src/shape.rs` uses `harfrust` in place of `rustybuzz`. One `ShapePlan` serves each built-in Malayalam face. One shaping buffer serves each thread. `rustybuzz` and its six dependencies leave `Cargo.lock`. The Malayalam tests pass with the same numbers.
2. `crates/layout/src/face_tables.rs` (and `face_analysis.rs`): `FaceTables::new(Arc<[u8]>, coords)`. It holds the letter set, advances, forbidden glyph sequences, lazy pair rows, `space_kern`, the gate, and the variable instance. `word_width` is the table path, else the word cache (4,096 entries for each thread, words up to 32 characters, `FxHasher`), else `harfrust`. `unit_width(text, range)` adds the single neighbour spaces when the font kerns the space. A broken font gives `FontError`.
3. `FaceTables::glyphs(text, &mut Vec<PlacedGlyph>)`: glyph id, `x`, `y` and cluster, from the same shaper and plans. No cache.

`examples/face_tables_measure.rs` is the measurement program.

## Tests (`crates/layout/tests/face_tables.rs`, 12 tests)

Fixtures: OFL subsets of Inter (variable), Lato (static), Roboto (variable) and Fira Code (variable), 560 KB in all (`tests/fonts/README.md` has the licence notes).

- The table path equals `harfrust` on every word of the test text (274 words, with kerning pairs, ligatures, digits, accents, German, French, Cyrillic, a 112-letter word). Instances: Lato; Inter at default, `wght=700` and `wght=300 opsz=32`; Roboto at default, `wght=700` and `wdth=75`; Fira Code at default and 700. Difference 0.
- It equals `harfrust` on every pair of 107 characters and 9 x 9 x 107 triples at the same instances.
- The unit of a word sums to the width of the paragraph (within the rounding of each word).
- A broken font gives an error. 300 damaged copies of two fonts never panic.
- The glyph list has the width of the shaper, joins `fi` in Lato and kerns `AV`.

## Limit on the analysis

The offsets of a hostile font can point many rules at the same bytes, so the number of rules is not bound by the file size. The analysis takes at most 20 M steps. A font that needs more has no table path and the shaper does each word. The most steps of the seven full fonts is 0.57 M (Fira Code). Inter needs 0.24 M. The setup of Inter stays at 7.0 M instructions (callgrind, one run). No crafted hostile font was run: the test gives a real font a small limit.

## Findings

- `ttf-parser` does not read the `Device` table of a kerning pair (the offset is relative to the wrong table). A variable font that kerns the space only at a non-default weight looked like a font with no space kern. Inter at `wght=700` kerns "period, space" by 63 of 2048 units, so each sentence end was 0.5 px short at 16 px. Fix: at a non-default instance of a variable font, `new` shapes each letter with a space and checks it. Default instances skip this (no variable value exists there). Cost at `wght=700`: about 3 M instructions of setup.
- Text with no script (digits, punctuation) must be shaped as Latin. With no script `harfrust` ran no `GPOS` kerning for "//" and `".A`. This was a real difference between the pair rows and the shaper. The test found it.
- The analysis stops as soon as it has dropped more than 2 ASCII letters. Fira Code setup falls from 17.3 M to 11.0 M.
- Design deviation: the word cache holds font units, not 1/1000 em, because `unit_width` takes the space advances off before it converts.

## Cost (machine: this PC, shared and loaded; `instructions:u`, 3 runs, spread under 0.02 M)

`perf` wrapper from the scratchpad, release build without LTO. About 5 to 6 M instructions of process start are taken off (a `base` run that reads the font and text). Text: the `wiki` and `app` pages of the earlier measurement, fonts from `~/.cache/fontshape/fonts` (full fonts). Setup is `FaceTables::new` and one word. M instructions.

| Font (`wiki`) | Setup | Cold layout | Warm layout | Earlier `fastrows` (setup / cold / warm) |
| --- | --- | --- | --- | --- |
| Inter | 7.0 | 18.7 | 5.5 | 6.9 / 18.7 / 5.3 |
| Roboto | 0.9 | 13.4 | 7.7 | 0.8 / 14.0 / 8.1 |
| Lato | 2.3 | 28.8 | 15.4 | 2.2 / 32.5 / 18.4 |
| Source Serif 4 | 1.7 | 14.8 | 7.9 | 1.6 / 15.5 / 8.4 |
| EB Garamond | 2.0 | 13.4 | 6.2 | 1.8 / 13.8 / 6.3 |
| Fira Code (gate on) | 11.1 | 39.3 | 4.6 | 17.3 / 35.0 / 4.7 (no gate) |
| Open Sans | 0.6 | 10.3 | 6.2 | 0.5 / 10.7 / 6.3 |

Every cell is within 20 % of the earlier number, except Fira Code cold (+12 %, all words shaped, a lock and a plan lookup for each) and the small setups (Open Sans +0.1 M, Roboto +0.1 M). Two first versions were over: an allocation for each word with spaces (Roboto, Lato and Source Serif warm +50 %), and a binary search for each letter of a word in the ligature check (Lato warm +25 %). Both are fixed. The `app` text agrees in the same way (cold within +11 %, warm within +7 %).

Heap bytes (counting allocator, `wiki`, includes the shaper's own structures; font file not counted): the tables of `FaceTables` itself are 10 KB at setup (Inter 9.96 KB) and 53 to 67 KB after one page, mostly the pair rows (43 KB on Inter). Whole instance after setup: Inter 125 KB, Roboto 41 KB, Lato 82 KB, Source Serif 49 KB, EB Garamond 61 KB, Open Sans 23 KB, Fira Code 187 KB. After one `wiki` layout: Inter 186 KB, Roboto 101 KB, Lato 170 KB, Source Serif 113 KB, EB Garamond 119 KB, Open Sans 81 KB, Fira Code 320 KB (all words in the cache). Inter at `wght=700` after `wiki`: 189 KB. These numbers include the program's own line list (about 200 KB is outside, made before the count).

## Cost gate

- Layout rows: `cost_matrix.sh -g 'bare-stress run'`, 180 rows (the 88 layout cases at two sizes, plus), base `c74a5e11`. glibc: mean -0.049 %, 0 rows over +0.5 %, 0 failed. jemalloc not run (no row was over under glibc). One row moved the other way: `text-uppercase` -2.7 % and -2.9 % (hypothesis: allocation order changed with the removal of `rustybuzz`; not investigated).
- Binary size (release, stripped, x86_64): `bare-mcp` 48,602,344 to 49,158,456 (+556,112, +1.1 %). `bare-drive` 31,220,392 to 31,780,664 (+560,272). `bare-stress` 6,660,280 to 7,173,344 (+513,064). The design estimate was +456 KB for the swap, and +35 KB for the table path.
- Pages without web fonts: nothing on the built-in face path changed. Malayalam clusters now call `ShaperFont::new` on each cache miss.

## Not done and not tested

- No call site. No `Face::Web`, no per-letter widths (`font::widths`), no line breaking, no paint.
- Right-to-left runs: the glyph list is in visual order, and no bidi is applied. Not tested with Arabic.
- Windows not run. Wall time not measured.
- Space kerning is detected from pairs only. A rule that kerns the space only in a context of three glyphs is not found (hypothesis: rare).
- A font with `FeatureVariations` takes no table path (every word is shaped). No fixture has one.
- `unit_width` with a word range that is not on a character boundary panics: the caller owns that.
- The analysis reads the default instance (`GSUB` and `GPOS` rules). At other weights the test shows equality on four fonts only.
- Malayalam cost: `text-*` rows do not use Malayalam. The Malayalam path after the swap is not measured for instructions.
- Clippy style warnings in `face_analysis.rs` (code copied from the harness) are left.
