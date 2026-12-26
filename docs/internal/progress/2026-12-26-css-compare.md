# CSS compare with Chrome, and the blank page of an inline sticky box

`position: sticky` on an inline box that is not atomic stopped each render, so the window had no page. The box now stays at its normal place and the page is drawn. `Areas::gate` is gone: this was its only use. A script that reads the geometry of such a page now gets an answer and not a gate.

`tools/css/compare.py` compares bare with headless Chrome:

- `probes`: 116 small cases, each with and without one CSS declaration. It prints a verdict for each case and a score.
- `support`: the Baseline "widely available" properties (`tools/css/baseline.tsv`, web-features 3.51.0) that `CSS.supports` accepts.
- `pages URL...`: Chrome and bare side by side.

## Numbers

Machine: archMachine, Chrome 159.0.8154.112.

| Check | Installed bare-drive (2026-12-26) | This change |
|---|---:|---:|
| Probes ok | 43 of 111 | 43 of 111 |
| Probes with no frame | 1 | 0 |
| Baseline properties accepted | 206 of 391 | 206 of 391 |

Five more probes are skipped, because Chrome shows no change for them here. The probes were run once on each build.

Cost: `tools/js/instr.sh` (`instructions:u`, minimum of 3, glibc), release, main d7ca0d16 against this change.

| Row | main | This change |
|---|---:|---:|
| `scroll_load 1000 300` | 3,448,216,051 | 3,448,213,213 |
| `scroll_load 10000 300` | 13,245,563,967 | 13,245,558,185 |
| `sticky_load 100 100` | 66,823,515 | 66,815,964 |

## Gaps

- The sticky inline box does not stick on a scroll.
- The probes compare pixels with a tolerance for the text. The score is a guide for the next work, not a conformance result. WPT is that check (`tools/wpt/run.py`).
- The probes do not cover scroll, hover or phone sizes.
