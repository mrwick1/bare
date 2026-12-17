# Malayalam shaping

Follow-up of pull request #1293 (built-in Malayalam face, letters drawn one by one).

## Change

- `crates/layout/src/shape.rs` shapes Malayalam with rustybuzz 0.20, one cluster at a time. A cluster is a consonant, the consonants that a virama, a dot reph or a ZWJ joins to it, and its signs. The result is cached for each thread (4,096 clusters).
- The fonts are subsets of Noto Sans Malayalam Regular (62,388 bytes) and Bold (61,016 bytes) with GSUB, GPOS and GDEF. They replace the 23,824-byte subset without layout tables.
- `font::widths` gives a cluster its shaped width on the first letter and 0 on the others. `font::width`, paint, the caret and hit tests (`page.rs`, `browser_rects.rs`), textarea wrap, ellipsis and control widths use it.
- `font::width_of` checks for Malayalam only after the face tables miss. `font::width` takes the cluster path only when it meets a Malayalam letter.
- The static table `advances::MALAYALAM` is removed. A single letter reads its advance from the face.

## Tests

- `crates/paint/tests/malayalam_shaping.rs`: glyph order of a pre-base sign and a split vowel, a conjunct as one glyph, ZWNJ, cluster ends, cluster widths on all faces, a conjunct drawn narrower than two letters, bold with more ink. The tests did not compile on main (no `shape` module).
- `crates/layout/src/breaks_malayalam_tests.rs`: a conjunct with its sign is one grapheme. It passed on main too; it guards the line break rule.
- Visual check, Linux, 2026-12-16: a page with conjuncts, chillus, split vowel signs, reph, bold and digits, in `bare-drive` and in Chrome 158 (headless, system Noto Sans Malayalam). The glyphs are the same by eye. The widths differ a little, because Chrome uses another font for Latin and punctuation.

## Cost rows

Machine: archMachine. Base: a8d1aafc. `tools/js/cost_matrix.sh -j4`, 3 runs per row, `-g 'run (inline|flex|table|block|float|grid|text-)'` (136 rows).

| Row | glibc | jemalloc | codegen-units=1 (glibc, jemalloc) |
| --- | ---: | ---: | ---: |
| `grid-dense 5000` | +3.438% | +3.260% | +3.721%, +3.528% |
| `grid-dense 50000` | +3.489% | +3.462% | +3.781%, +3.752% |
| `text-uppercase 100000` | +0.566% | +0.530% | +0.562%, +0.526% |
| `text-uppercase 1000000` | +0.541% | +0.537% | +0.540%, +0.536% |

All other rows are within the rule. `text-accents` and `text-chinese` grew by 9% and 7% in a first version that measured every non-ASCII word with the cluster iterator. They are within the rule now.

`grid-dense` has no text. Its profile shows the same functions with other inlining in `bare-layout` (hypothesis: the larger crate changes LLVM inlining; the features of shared crates did not change). `text-uppercase` pays one more compare for each letter in `width_of`.

## Not tested

- Kerning between clusters: there is none.
- `letter-spacing` on Malayalam: `font::extra` still counts the letters inside a conjunct.
- Web fonts (`@font-face`) still do not load.
- Vertical text and selection highlight inside a cluster.
