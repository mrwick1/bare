# Keep INSERT when a script moves the focus (2026-12-23)

## Problem

Teams opens a dialog at start and focuses its close button. The focus leaves the message box, so the shell left INSERT. The next letters that the user typed ran as shell keys. In one run on arjun-e16 they followed a hint link out of Teams.

## Fix

- `shell.rs`: when a script moves the focus from a field to another element, INSERT stays. The letters go to the page. When a script blurs the field to the body, INSERT ends, as before.
- `shell.rs`: a key follows the focus only when the key moved it (Tab, Escape, `i`). Before, every key read the focus again, so a key on a focused button ended INSERT.

## Tests

- New: `crates/bare/src/shell_focus_grab_tests.rs`, 2 tests. The first failed before the fix. The second checks the body case.
- `t`: all covering tests pass.

## Not tested

- Live Teams with the fix.
