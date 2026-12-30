# Short ways for `apply`, `parseInt`, `toString(radix)`, `instanceof` and `x | 0`

Pages call these natives often, and each took a general path that made text, a list or a full lookup.

## Design

- `f.apply(x, array)`: an array of plain data with no hole is copied in one step. No code of the page can run then. Other lists go element by element, as before.
- `parseInt(number)`: the text of a number from 1e-6 to 1e21 starts with all digits of its integer part. So the answer is the integer part, and no text is made.
- `toString(radix)` of an integer below 2^53 divides a `u64`, not a float.
- `instanceof`: the realm keeps the last function shape whose `Symbol.hasInstance` is the one of `Function.prototype`, with the prototype epoch. A change to an object of the chain changes one of the two.
- `x | 0` of a float below 2^63 is one cast. It was a float remainder.

Another design was a cache at each `instanceof` site. It needs a new cache kind in the main loop. One entry in the realm is enough while a page asks for one class in a row.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of `bare-drive`, base 05fe7f05c, 3 runs each, spread under 0.2%. Millions of instructions for the page.

| Loop | Before | After |
|---|---:|---:|
| `String.fromCharCode.apply` | 343 | 29 (12x) |
| `parseInt(i / 3)`, one million | 2,547 | 509 (5.0x) |
| `a instanceof A`, one million | 1,238 | 789 (1.6x) |
| `f.apply(null, a)`, one million | 2,284 | 1,657 (1.4x) |
| `(i * 1.7) \| 0`, one million | 382 | 301 (1.3x) |
| `parseInt('1234', 10)`, one million | 1,095 | 1,073 |
| empty loop with an add | 179 | 172 |

Cost rows (38, base ae0230c5f): mean -0.180% with glibc, none over the rule.

## Checks

- `small_natives_tests.rs`: holes, getters, changed `arguments`, elements on the prototype, integer edges up to 2^84, and `Symbol.hasInstance` that comes, goes or changes on a function, its base or its prototype.
- All 1,266 tests of `bare-vex` pass.
- test262 did not run for this change alone. It runs on this group of engine changes together, before the merge.
