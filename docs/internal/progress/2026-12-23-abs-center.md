# Centre a Fluent dialog (2026-12-23)

## Problem

Teams shows its dialogs with `position: fixed; inset: 0; margin: auto; max-width: 600px; height: fit-content`. Bare drew the dialog on the left edge, at the full height of the window.

## Causes

1. Bare did not know `height: fit-content`. The value was dropped, so the height was `auto`, and an `auto` height between two fixed sides fills the room.
2. `max-width` cut the width after the margins were solved. The `auto` margins stayed at 0, so the box sat on the left.

## Fix

- `values.rs`: `height` takes `min-content`, `max-content` and `fit-content`. They act as `auto`, except in the next point.
- `block.rs`: an absolute box with such a height takes its content height, also between two fixed sides.
- `block.rs`: when `max-width` or `min-width` changes the width of an absolute box, the margins are solved again (CSS 2.1, 10.4). `auto` margins now centre it.

## Tests

- New: `crates/bare/src/browser_abs_center_tests.rs`, 2 tests. Both failed before the fix and pass after it.
- `t`: all covering tests pass.

## Not tested

- `width: fit-content` stays unsupported. Code in `table.rs`, `inline.rs` and `block.rs` treats any width other than `auto` as fixed, so it needs its own change.
- The cost rows.
