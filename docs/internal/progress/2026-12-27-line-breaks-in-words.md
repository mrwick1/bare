# Lines break inside words where Chrome breaks them

2026-12-27. Branch `fix/pixel-breaks`, base `b3a9c094`.

## What changed

Before, a line could break only at a space. Now it also breaks after a hyphen (`memory-|efficient`), after a `?`, before an opening bracket that follows a sign, around a long dash, between Chinese letters, at a zero width space and at a `<wbr>`.

- `text::pieces` gives a `Piece::Part` where a line may break in a word. Layout and the smallest width use it.
- ASCII pairs follow the table of Chrome 159. We asked Chrome for each of the 8,836 pairs. The table is not the one of Unicode: no line breaks after a `/`.
- A pair with a letter outside Latin asks ICU (`LineSegmenter`, without the Thai dictionaries).
- A line may also break between two text nodes: `foo-<b>bar</b>`.

A soft hyphen does not break a line yet. Chrome shows a hyphen there, and we do not draw one.

## Cost

A word now needs one look at each letter: the advance table also marks the bytes that end a word. `bare-stress`, instructions, base `2b0c4784`, 3 runs on this machine:

| Row | Change |
| --- | --- |
| `text-words 1000000` | -12.7% |
| `text-one-letter-words 10000000` | -11.0% |
| `text-pre-tabs 10000000` | -22.2% |
| `inline-paragraph 200000` | -12.6% |
| `floats-one-tall 200000` | -10.4% |
| `inline-breaks 200000` | +0.96% (over the rule) |
| `table-many-rows 200000` | +0.54% (over the rule) |

The base has no text grid change (#1466 is `b3a9c094`, the row base is one merge older), so the rows show the sum of both.

## Pixels

30 pages, same fonts, share of pixels that differ from Chrome. Mean 16.08% before, 14.63% now. The scores before are from before the last commits of #1466.

| Page | Before | Now |
| --- | --- | --- |
| rust-lang.org | 2.06 | 0.97 |
| Rust book | 2.36 | 1.67 |
| Wikipedia CSS | 4.60 | 3.52 |
| GitHub linux | 2.30 | 1.58 |

Not tested: Thai, Khmer and Lao text, `word-break: keep-all`, wall time.
