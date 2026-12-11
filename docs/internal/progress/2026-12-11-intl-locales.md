# Intl: 31 non-English locales (2026-12-11)

Fixes OFS-102. Intl formatted a date of a non-English locale as en-US, because Bare had data for 5 English locales only.

## What changed

- `tools/js/intl_locales.mjs` lists 36 locales. All generators read it. The new locales: ar, cs, da, de, el, es, es-MX, fi, fr,
  fr-CA, he, hi, hu, id, it, ja, ko, ms, nb, nl, pl, pt, pt-PT, ro, ru, sv, tr, uk, vi, zh, zh-TW. `zh-Hant` maps to zh-TW.
- Dates (`intl_gen.mjs`, `intl.rs`): up to 3 name sets for months and weekdays, flexible day periods, glue templates for date
  and time (the time can come first), the separator of fractional seconds, and an offset form for zone names (`tz_names.rs`).
- Numbers (`intl_num_gen.mjs`, `icu.rs`): a part template for each style and sign, the currency symbols of each locale, the
  spacing of the symbol, and the NaN text. ICU4X gives the digits, separators, grouping and plural rules. The English path
  is unchanged; the other locales take the cold `format_local`.
- `DateTimeFormat`, `NumberFormat`, `PluralRules` and `Segmenter` accept every locale. `RelativeTimeFormat`, `ListFormat`,
  `DisplayNames` and `Collator` keep the English locales only.
- Fallbacks to en-US: a `DateTimeFormat` with `timeZoneName`; a `NumberFormat` with `style: "unit"`, a notation other than
  standard, or `currencyDisplay: "name"`.
- See resources.md, "Non-English locales", for the deviations from Node.

## Tests

- `bi_intl_locales_tests.rs`: 1,953 Node 22.18 cases (`tools/fixtures/js/intl-locales-cases.txt`) and 2 fallback tests. They
  fail on main and pass here. Left out: vi cardinal and es ordinal plurals, where CLDR 49 (ICU4X) differs from CLDR 47 (Node).
- `t --max 40` on the touched files passes. `emulation_locale_tests.rs` (bare and mcp) pass; fr-CA now has data, so the
  no-data case uses sw-KE.
- The cases of `intl-cases.txt`, `date-cases.txt`, `intl-locale-cases.txt` and `bigint-cases.txt` (261) were run in a
  temporary test on main and here. The same 47 cases differ from the recorded output on both (old error texts and BigInt
  options), so English output does not change.
- Release `bare-mcp`: the report case gives `11/12/2026`, as Node does. Main gave `12/11/2026`.

## Cost rows

Machine: archMachine. Base: `89ff18f7` (origin/main). New: this branch. Release builds of `-p bare-vex -p bare --examples`
and `bare-stress`. 394 rows, glibc. No row is over +0.5%, so jemalloc did not run. Mean +0.018%. 2 rows
(`console_load retain 1` and `retain 10`) fail to run on both trees.

## Binary size

Stripped release `bare-mcp`: 39,126,672 B to 39,366,256 B (+239,584 B, +0.61%).

## Source size

Source: 208 added lines, plus the generated tables. Tests: 65 added lines.

## Not tested

Windows (the data is baked, so the code path is the same). Chrome: nothing was compared. Locales outside the 36.
