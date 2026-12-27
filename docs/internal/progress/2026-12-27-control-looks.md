# Form controls: disabled looks, the arrow of a select, and font-size: smaller

2026-12-27

Form controls on docs.python.org and other pages did not look as in Chrome.

## Causes

1. A disabled control looked like an enabled one.
2. The arrow of a `<select>` had another place, size and color. A select that the page styles had no arrow.
3. A `<select>` was one pixel too tall for some font sizes: Bare counted the line gap of the font. It also used `line-height`, which Chrome
   ignores for a select with its native look.
4. A check box or a radio button that is not a square was stretched. Chrome draws the largest square in the middle.
5. `font-size: smaller` was divided in 32 bits: 14.4 px gave 11.99 px. Chrome gives 12 px.

## Change

- `ua.css` has rules for `:disabled`. `Builder::native` draws the lighter layer and the disabled colors.
- `Builder::arrow` draws the "v" as Skia strokes it: 8 by 4 px, 2 px wide, flat ends. It is at the left for text from right to left.
- `controls::select_line` is the line height of a select.
- `larger` and `smaller` use 64 bits.
- `USES_DISABLED` is the flag of a rule with `:disabled` or `:enabled`. These read only attributes, so a click in a check box still keeps the
  layout, although `ua.css` has such rules now.

## Result

Pixels that differ from Chrome 159 at 1280x800: docs.python.org 323 before, 4 after. No other page of the 30 got worse.

Cost: the 180 `bare-stress run` rows against main, one run per row. The mean change is +0.146% (glibc) and +0.304% (jemalloc, the 18 rows
that glibc put over +0.5%). No row is over +0.5% under both. The cause is the five new rules in `ua.css`: about 40,000 instructions for each page.

## Not done

- `progress`, `meter`, the inputs `range`, `color`, `date`, `time`, `month` and `week`, and a select with more than one row have no native look.
- `getComputedStyle` gives the author `line-height` of a select, and the text color for the border color of a disabled file input.
- The inner corner pixels of a button and of a radio button are one level off.
