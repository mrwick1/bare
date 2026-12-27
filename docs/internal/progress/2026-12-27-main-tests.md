# Tests that failed on main (2026-12-27)

Seven tests failed on main at `a3ddcf8d8`. One of them failed only on a busy machine. `tools/ship.sh` stops at a failing test, so they blocked other work.

| Test | Cause | Change |
| --- | --- | --- |
| `regexp::canon_class_tests` (2 tests) | Rust 1.101 has newer Unicode data. Four letters have an uppercase form now: U+0277, U+027C, U+AB4B, U+AB4C. The table did not have them, so `/[ɼ]/i` and `/ɼ/i` used different rules. | Generated `regexp_canon_table.rs` again. |
| `navigator_has_the_fixed_chrome_like_values` | `'mediaDevices' in navigator` was true with WebRTC off. A page that looks for the name then reads `undefined`. | The getter is there with `BARE_WEBRTC=1` only. |
| `paint_shows_the_bitmap` | Scaled pictures have the smooth edges of Chrome now. The test expected a hard edge. | The test expects `#ff7070`. Chrome 159 gives this pixel for the same page. |
| `a_late_stylesheet_that_never_comes_shows_as_a_wait` | A sheet that a script adds does not hold the first paint any more. | Two tests: a sheet of the HTML shows as a wait, a sheet of a script shows as missing. |
| `cancellation_during_an_event_wait_does_not_resend_input` | The test started its 50 ms timer before the click. On a busy machine the timer ended first and cancelled the click. | The timer starts after the click. |
| `block::tests::a_very_deep_tree_stops_at_the_limit` | A debug build needs more stack for 400 levels than a test thread has, so the test process ended. | The test runs on a thread with 64 MB of stack. |

Not tested: a page that uses `navigator.mediaDevices` with `BARE_WEBRTC=1` in a real call. The WebRTC unit tests pass.
