# Pictures in a flex container: sizes from the ratio

2026-12-27. Branch `fix/flex-pictures`, base `b0d2625d4`.

## What changed

A picture with a ratio got a wrong size in a flex container. On go.dev, six logos had no height and did not show.

- **Column.** The height comes from the width and the ratio, also with `align-items: center`. The width is the height times the ratio, cut to 1/64 px, as in Chrome.
- **Row.** The height comes from the main size and the ratio. `min-height` and `max-height` count after that.
- **A picture with a ratio and no size** fills its room. `max-width` and the other limits count.
- **`auto` margins** on the main axis share the free room. The rest of 1/64 px goes to the next margin.

The code is `picture_basis` and `picture_tall` in `crates/layout/src/block.rs`, and `crates/layout/src/flex.rs`.

## Pixels

Pixels that differ from Chrome 159, of 1,152,000.

| Page | Before | After |
|---|---:|---:|
| go.dev | 13,922 | 8,451 |

getbootstrap, react.dev, nodejs.org, nextjs.org and pypi.org have the same count as before. The tests in `crates/layout/tests/flex_pictures.rs` hold the sizes that Chrome gives.

## Cost

82 rows of `cost_matrix.sh` (layout, flex, inline, grid), against `dd3c87c0b`, both allocators, instruction counts on archMachine. The mean is -0.250% with glibc.

One row is over the rule: `bare-stress boxes-deep-inline 20000`, +0.558% glibc and +0.506% jemalloc. The base is older than the parent branch, so a part of it can come from there (hypothesis).

Not tested: wall time, Windows.
