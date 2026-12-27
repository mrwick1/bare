# The last small differences: curves of SVG, emoji and the pen

2026-12-27. Branch `fix/small-pixels`, base `dee92f805`.

## What changed

- **Curves.** Skia cuts each curve of a fill at the edges of a raster tile of 256 px before it makes lines of it. We do the same (`crates/paint/src/clipper.rs`), so the soft pixels of a curve that crosses a tile are the same as in Chrome.
- **Round boxes in SVG.** A `rect` with `rx` uses the same curve as a round corner in CSS.
- **Emoji.** The size of the bitmap that we shrink is the next larger one, as in Chrome.
- **The pen.** The places of the letters on a line are sums in fixed point. A long line has no drift.
- **Speed of text.** A space between two words, and words in capitals, take a shorter path. This pays back a part of the cost of PR #1531.

## Pixels

| Page | Pixels that differ from Chrome 159 |
|---|---|
| danluu.com | 7 (1 level each) |
| Rust book | 105 |
| Bootstrap album | 414 |
| rust-lang.org | 510 |
| react.dev | 1,198 |
| vuejs.org | 1,504 |

`svg_round_box.rs` and `svg_tile_curves.rs` hold values of Chrome.

## Cost

Instructions against main at `9a6093884`. That base is older than PR #1531, so the text rows hold the cost of that PR too.

| Row | This branch | Main with PR #1531 |
|---|---:|---:|
| `text-words` | under 0.5% | +1.2% |
| `text-one-letter-words` | under 0.5% | +1.5% |
| `text-accents` | +0.9% | +1.3% |
| `text-uppercase` | +4.5% | +5.8% |
| `text-chinese` | +0.6% | under 0.5% |
| `text-pre-tabs` | +7.5% | under 0.5% |

Over the rule because of this branch, for the debt list:

- `text-pre-tabs` 1,000,000 and 10,000,000: +7.2% and +7.5%. This is 3 instructions for each tab or newline in `pre`. Text that collapses its spaces gains from the same test.
- `browser_load svg 1` and `svg 10`: +0.57% and +0.55% (glibc). A curve that crosses a tile is cut.
- `text-chinese` +0.62%, `grid-inline-grids` +0.63%, `inline-pre-lines` 200,000 +0.52%.

## Gaps

- An emoji is 1/64 px narrower than in Chrome. Chrome takes its width from the bitmap, and we take it from the `hmtx` table.
- An ellipse that crosses the edge of a tile can be off by 22 of 255 in single pixels.

Not tested: wall time, Windows.
