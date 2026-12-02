# `text-overflow: ellipsis` (2026-12-02)

Beta ticket OFS-52, part 1. Bare did not know `text-overflow`, so a clipped line showed cut text and no "…".

## What changed

- `text-overflow: clip | ellipsis` is a picture property (`css/src/values.rs`). It adds no memory to a style. `getComputedStyle(el).textOverflow` reads it (`bare/src/browser_style.rs`). The picture-name gate in `picture_expand` now lets names that start with `t` in.
- Paint (`paint/src/display.rs`): a clipping box with `text-overflow: ellipsis` records its content right edge. A text run whose parent is that box and which ends past the edge is cut so that the letters and a "…" fit (`ellipsize`).
- Limits: the text must be a direct child of the box (a run inside a `<span>` is not cut). A scrolled box uses the edge of its unscrolled content box. Letter and word spacing are not counted in the cut.

## Tests

- `paint/tests/text_overflow.rs` (3), `bare/src/browser_computed_text_overflow_tests.rs` (1), one line in `values::tests::keyword_properties`. The paint test failed before the fix.
- `bare-drive` on a local page (300x120): `#a` with `text-overflow: ellipsis` shows "The quick b…"; `text-overflow: clip` shows "The quick bro".

## Cost rows

Machine: archMachine. Base: origin/main `813fb84f`. `tools/js/cost_matrix.sh -g 'style_load|cssom_load|preload_load style'`, 18 rows, 3 runs each (minimum), glibc. No row is over +0.5%. Largest: `preload_load style 1` +0.071%, `style_load attrs 1` +0.071%. Lowest: `cssom_load computed 10` -0.118%. Mean 0.000%. Jemalloc did not run: no row was over the limit.

The rows do not run the paint code. No paint row exists in `cost_rows.txt`.

## Not tested

Windows. A scrolled box. An ellipsis in an inline element. `direction: rtl`. The offstage tools (the check used `bare-drive` from this branch).
