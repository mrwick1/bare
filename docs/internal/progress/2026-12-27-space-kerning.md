# Kerning of spaces, and small capitals as Chrome makes them

2026-12-27. Branch `fix/space-kerning`.

## What was wrong

- A font can kern a space with the letter after it. Bare put that kerning in the width of the word. At the start of a line the space is gone, but its kerning stayed, so the text after it was off by up to a pixel.
- Small capitals had exactly 0.7 of the text size. Chrome rounds that size to whole pixels.
- `unicase` and `all-small-caps` changed the wrong letters.

## What changed

- The kerning of a space and the letter after it is in the width of the space (`text.rs::space_width`). It goes away with the space. A newline or a tab that shows as a space kerns as a space.
- `Transform::Caps` holds the kind and the size. A run is cut where small letters and other letters meet, as in Chrome, and no kerning goes across.
- `all-small-caps` makes all text small. `unicase` leaves the small letters.

## Tests

`crates/layout/tests/space_kerning.rs`: 4 tests.

## Check

1280x900, one run each against Chrome 159, all pixels that differ and pixels with a clear difference: go.dev 1.36/0.64% to 1.00/0.42%, docs.python.org 0.25% to 0.23%.

## Cost

42 rows. 30 rows outside of the text rows: none over. 9 of the 12 text rows are over the rule with both allocators, also at `codegen-units=1`:

| Row | glibc | jemalloc |
|---|---|---|
| `inline-one-line-nowrap 200000` | +0.681% | +0.630% |
| `text-accents 100000` | +1.273% | +1.221% |
| `text-accents 1000000` | +1.308% | +1.302% |
| `text-one-letter-words 1000000` | +1.469% | +1.415% |
| `text-one-letter-words 10000000` | +1.498% | +1.493% |
| `text-uppercase 100000` | +5.562% | +5.216% |
| `text-uppercase 1000000` | +5.797% | +5.757% |
| `text-words 100000` | +1.096% | +0.971% |
| `text-words 1000000` | +1.196% | +1.179% |

That is 4 instructions for each plain word and 40 for each word with a letter outside ASCII in capitals. A cold `Caps::width` and a `Transform` of 4 bytes did not change it. Hypothesis: the match on `Transform` has a value with fields now.
