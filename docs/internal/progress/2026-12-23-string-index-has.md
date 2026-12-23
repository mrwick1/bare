# 2026-12-23: `in` finds the characters of a String object

## Problem

Teams chat uses CKEditor 5 v39. Its renderer calls `Array.prototype.slice.call(text)` on a string. With the host layer active, `0 in Object("ab")` returned false. `slice` then gave holes, and CKEditor threw "deleteData offset 2 > length 1". One letter was lost and Enter did not send the message.

## Cause

`has_prop` in `crates/vex/src/interp_rt.rs` asked the host walk first. The host walk does not see the characters of a String wrapper, because no shape holds them. It answered Miss.

## Fix

`has_prop` checks `has_string_own` before the host walk.

## Tests

- New: `crates/bare/src/browser_string_index_tests.rs`. It failed before the fix (`[null,null]|false|false|false||true`) and passes after.
- `t`: 9 tests pass.
- Live: Teams chat on arjun-e16 sent "bare check 184417" to the self chat.

## Cost

Not measured. The change adds one check to the `in` operator on objects. The Vex micro rows (`interp_load`) did not run.
