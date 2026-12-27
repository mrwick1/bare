# The text of inputs and textareas: line height, placeholder and clip

2026-12-27

The hint in the search box of pypi.org was 8 px too low and cut at the bottom. The box has `line-height: 50px` in 34 px of content, and Bare put
the line of the placeholder at the top of the content.

## Changes

- The placeholder of an input has the baseline of the value, as in Chrome (`controls::field_baseline`). Both are in the middle when the line is taller
  than the content.
- The line of an input is `normal` when `line-height` is not taller than the letters, or when `height` is taller than it
  (`text_control_inner_elements.cc`). Before, `line-height: 10px` made a box of 10 px.
- The padding shows a line that is taller than the content. Before, the content box cut it.
- `::placeholder` sets the font of the placeholder, not only its colour.
- A textarea uses `line-height` for its text, its caret, a press and its scroll range. Its placeholder wraps.

## Result

A lab page with 26 fields: 7,133 pixels that differ from Chrome to 0. pypi.org at 1280x900: 3,063 to 671.
ui.shadcn.com: 11,586 to 11,148. The other 28 pages do not change.

## Cost

Not measured. Pages without fields run the same code. A field reads one more property.

## Not done

- `letter-spacing` and `word-spacing` have no effect in a field.
- `getComputedStyle(input, '::placeholder')` gives the `line-height` and the colour of the input when no rule sets them.
