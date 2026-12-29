# Progress bars, meters, sliders and color inputs

2026-12-27

Bare drew `<progress>` and `<meter>` as empty text, and sliders and color inputs as text fields. They now have the size and the look that Chrome gives them.

## Changes

- `ua.css` has the rules of the four controls. `controls.rs` has their own sizes and the baselines of the slider and the color input.
- `display/meters.rs` draws them: the track, the value, the thumb, the swatch, `accent-color` and the disabled colors. A page that styles the border,
  the background or the corners of a bar gets the plain look, as in Chrome.
- A slider and a color input always have a value. `value` gives it, cut to the range and put on a step (`controls::slide`). The picture follows a value
  that a script sets.
- A length in `vertical-align` is cut to 1/64 px toward zero, as in Chrome.

## Result

Pixels that differ from Chrome, by at most one level each after the change:

| Test page | Before | After |
| --- | --- | --- |
| The four controls | 41,504 | 972 |
| The same, with styles of the page | 27,419 | 861 |

No page of the 30 real ones gets worse. They show none of these controls in the first view. developer.mozilla.org changes with its ad: main also gives
62,482 or about 10,400.

## Cost

`cost_matrix.sh -g 'bare-stress run|style_load'`, 188 rows, base c89709a42. No row is over the rule under both allocators. The mean is +0.19% with
glibc and +0.34% with jemalloc. That is about 30,000 instructions for each page, for the new rules in `ua.css`.

## Not done

- Vertical bars, the ticks of a `<datalist>`, and the movement of a `<progress>` with no value.
- `::-webkit-slider-*`, `::-webkit-progress-*` and `::-webkit-meter-*`.
- Chrome keeps the exponent of a slider value (`1e1` gives `1e+1`). Bare gives `10`.
- Date and time inputs and list boxes are next.
