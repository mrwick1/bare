# Web fonts: face set, matching and loader (build steps 2 and 3)

Branch `feat/web-fonts-loader`, on `99a6dc68` (PR #1446). Layout does not use the faces yet. No page downloads a font until step 4 calls `Page::font_request`.

## What changed

- `css/src/font_set.rs`: `FontSet`, `WebFace`, `State`, `Request`. Matching follows CSS Fonts 4 as Chrome 159 does it.
- `bare/src/fonts.rs`: the loader. `Page::font_request(face)` is the entry point for step 4. `fonts_step` runs at the end of `images_step`. `Page::fonts_pending` waits at most 3 s. Both waits in `drive/src/run.rs` use it.
- `stress`: `bare-stress fuzz font`.
- Deviation from the design: `FontSet` lives in `bare-css`, not in `Document`. `bare-css` depends on `bare-html`, so `Document` cannot hold a css type. The loader holds the set in `Page`, built from `RuleSet::font_faces()`.
- The set is per document. Bytes are not shared between documents (the image loader does not share either). The client cache keeps the download.

## Matching (verified in Chrome 159, headless, own profile)

130 cases from `document.fonts.load(font, text)`, in `font_set_tests.rs`. Chrome differs from the standard in one place: the greater-slope-first rule starts at 14 degrees, not 11 (tested at 13.5 and 14). Later rule wins for equal faces (checked with two files). Ties between two different candidates with the same distance are left out: Chrome's winner there is not the sheet order. We take the later rule (hypothesis).

## Sizes (`size_of`)

`FontSet` 80, `WebFace` 136, `FontFace` 112, `State` 24, `Fonts` (in `Page`) 200 bytes.

## Crates

- `wuff` 0.2.10: MIT, 1102 lines, no `unsafe` (grep), `no_std`. It uses `brotli-decompressor` 6.4.2. `bare-net` moved from 5.0.3 to the same version, so one copy builds. The 17 `encoding` tests of `bare-net` pass. `bytes` and `flate2` were in the lock already.
- `ttf-parser` 0.25.1: already built through `ab_glyph`. Now a direct dependency of `bare` and `bare-stress`. Its `unsafe` is not checked (to verify).
- Binary size: `browser_load` example is 4.7 KB smaller (27,961,640 to 27,956,968). The linker drops the loader, because nothing calls it yet. The real change shows in step 4.

## Checks

- `t`: 49 passed. New tests: 6 in `font_set_tests`, 8 in `fonts_decode_tests`, 12 in `fonts_load_tests`. A mutation (CORS check off) made the CORS test fail.
- Fuzz: `bare-stress fuzz font`, 60 s, seed 1: 0 failures. 150,000 inputs take 0.7 s, so most inputs fail early (hypothesis: byte mutations break the header checks).
- Found by the fuzz target: a WOFF 1 table that says 3.7 GB made `wuff` reserve it. Fixed with an own inflater and the 16 MiB limit. WOFF 2: `wuff` caps its output at 128 MiB and a ratio of 100, so a hostile file can use up to that much for a moment before the 16 MiB check (hypothesis: not measured).
- Cost rows (`cost_matrix.sh -g 'style_load|sheets_load|cssom_load|browser_load'`, base `99a6dc68`, 38 rows, perf wrapper): 0 rows over +0.5%, mean +0.013% glibc. Jemalloc ran for no row. There are no `page_load` rows in `cost_rows.txt`.

## Not done or not tested

- No Windows run. No real font site. No layout or paint use. `font-display` is not read.
- Failing tests first: done for matching and decode. The loader tests came after the code.
- Not tested: blob: font URLs, `file:` fonts, redirects, many documents at once.
