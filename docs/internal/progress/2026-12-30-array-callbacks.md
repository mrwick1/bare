# `map`, `filter`, `for-in` and `Object.keys` do less per element

The array methods called a native function for each result, and the result array grew step by step. `for-in` left the main loop for each key. `Object.keys` made two lists and sorted one.

## Design

- `Op::ArrayPut`: the built-in scripts write a result with one instruction. A plain array takes the value direct. Each other object goes the full way (`CreateDataProperty`).
- A new array of at most 1,024 elements gets its room at once. A longer list may have many holes, so it still grows.
- `for-in` reads the next key from the shape in the main loop, while the object keeps the shape that it had at the start. No code of the page runs in between.
- `Object.keys` reads the names from the shape when the object has no name that is an index.

Another design was to write `map` and `filter` in Rust. Then each callback enters the interpreter again, which costs more than the call from a script.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of `bare-drive`, base 05fe7f05c, 3 runs each, no spread at this precision. Millions of instructions for the page.

| Loop | Before | After |
|---|---:|---:|
| `map` | 1,125 | 715 (1.6x) |
| `map` of 3 elements | 1,945 | 1,611 |
| `filter` | 920 | 819 |
| `flatMap` | 1,602 | 1,390 |
| `sort` of numbers with a comparator | 1,297 | 1,173 |
| `sort` of objects with a comparator | 1,418 | 1,301 |
| `Object.keys` of 4 names | 1,651 | 1,267 |
| `Object.entries` of 4 names | 5,022 | 4,639 |
| `for-in` over 4 names | 3,674 | 2,870 |
| `reduce` | 651 | 657 (+0.9%) |
| empty loop with an add | 179 | 186 (+4%) |

The empty loop is slower. Hypothesis: the main loop has two more instructions, so the compiler places its code in another way.

Cost rows (38, base ae0230c5f): mean +0.032% with glibc, none over the rule.

## Checks

- `array_put_tests.rs`: setters on `Array.prototype`, holes, lists that a callback changes, results that are frozen, proxies or other classes, stable sorts, and `for-in` over objects that change in the loop.
- All 1,266 tests of `bare-vex` pass.
- test262 did not run for this change alone. It runs on this group of engine changes together, before the merge.
