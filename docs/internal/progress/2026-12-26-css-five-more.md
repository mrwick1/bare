# Accent colors, anchors, content-sized fields, initial letters and the resize grip

Follows [the CSS Baseline work](2026-12-26-css-baseline.md). `tools/css/compare.py probes` gives 110 of 111 (105 before). `paint-order` is the
last one: 3.1% of its pixels are different. Hypothesis: the font outlines. The list of 391 Baseline properties stays at 391 accepted.

## What works

- `accent-color` colors a checked checkbox and radio button. The mark is dark gray where white is hard to see. The marks grow with the box.
- `anchor-name`, `position-anchor` and `anchor()` in the insets of an absolute box, also in `calc(anchor() + length)`, with a fallback.
- `field-sizing: content` for text fields, `<select>` and `<textarea>`. The box follows the text that the user types.
- `initial-letter`, with a sink, for `::first-letter`.
- `resize`: the grip, and the drag that writes `width` and `height` in the `style` attribute. A press on the grip does not move the focus.

The numbers in `browser_css_five_tests.rs` and the sizes of the drag come from headless Chrome.

## Design

The new properties are rare ones (`crates/css/src/rare.rs`). A style that sets none of them does not grow. The walk that finds anchors
(`crates/layout/src/anchors.rs`) starts at the first `anchor()` of a containing block. The document keeps typed text only for a control with
`field-sizing: content`.

`block::sized_with` runs once for each level of the tree. The new code is in functions of its own, so that a deep tree needs no more stack: the
smallest stack for the test of 400 levels is 2032 KB, and 2044 KB on main (debug build).

## Gaps

- `<progress>` and `<input type=range>` are not drawn, so `accent-color` has no effect on them.
- Anchors: no `position-area`, `anchor-size()`, `anchor-scope` or `position-try`. `start` and `end` are for text from left to right. A box does not
  follow an anchor inside a scroll container.
- `initial-letter` keeps the space at the sides of the glyph. Chrome cuts it, so an "H" of three lines is about 10px narrower there.
- A number field with `field-sizing: content` has no room for the spin button: 26px, and 41px in Chrome.
- `resize`: `inline` and `block` are for horizontal text. The pointer shows no resize cursor. A scroll during the drag does not move the grip.

## Cost

Ryzen 9 5900HX, instruction counts, `0f42ade8` against this change on the same base. 64 rows of `style_load`, `sheets_load`, `scroll_load`,
`cssom_load`, `geometry_load`, `platform_load`, `select_load` and `browser_load`: mean +0.06% (glibc). 61 rows are in the rule. The other
three, with one run per allocator in the matrix, and 3 runs per side at `codegen-units=1` (spread below 0.04%):

| Row | Matrix | `codegen-units=1` | |
|---|---|---|---|
| `platform_load query 10` | +2.17% | -0.12% | in the rule |
| `platform_load query 1` | +0.76% | +0.74% | over: 0.44 million instructions, once |
| `scroll_load 10000 300` | +0.67% | +0.86% | over |

A profile of `scroll_load` shows no single cause: the difference is spread over many functions of the layout. Hypothesis: other inlining choices.

## Not tested

- The drag in a visible window. The tests send the pointer events to the page.
- test262 and WPT were not run.
