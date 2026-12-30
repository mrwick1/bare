# `calc()` times, transitions that turn early, and the ARIA properties

A comparison of 54 small animations with Chrome showed three gaps in Bare.

- `animation-duration: calc(...)` made the declaration bad, so the animation did not run. The times and the iteration count now accept `calc()`, `min()`, `max()`
  and `clamp()`. A page often multiplies a delay by a custom property for a list that enters in steps.
- A transition that turned back before its end took the full duration. It now takes the reversing shortening factor of CSS Transitions 1, so a turn after 30% of
  the way takes 30% of the time.
- `element.ariaPressed` and the other ARIA properties, and `element.role`, did not exist. A page that writes them did not change the attribute, so
  `[aria-pressed=true]` did not match. They are made at the first read or write (`browser_aria.rs`).

## Numbers

Machine: archmachine (16 threads). Base `9ce4309e2`.

- The same 54 animations against Chrome, 1 run: 39 are equal, 35 before. None was lost. 7 of the 15 others need `element.animate()`.
- 26 cost rows (`style_load`, `handler_load`, `web_apis_load`, `platform_load`), user instructions, minimum of 3 runs, glibc: from -0.085% to +0.124%. No row is over
  the rule.

Not tested: the full test suite, WPT, and the whole-browser load journeys.
