# `array.length`, `map` and `filter` on short arrays cost half

Three costs that each script pays:

- A read of `array.length` took the slow path of the property read: about 550 instructions, six times an element read. Each `for (i < a.length)` paid it for each step.
- `map`, `filter`, `some`, `find` and others made an `arguments` object at each call to look for `thisArg`. They also called four helper functions and looked for the species of
  the array through the prototype chain. A `map` over two elements cost 9,500 instructions.
- `i in a` in these methods went through the general property test for each element.

Now the slow path of a property read gives the length of an array first. The methods take `thisArg` as a parameter, have the common case of the helpers in place, and
make a plain array when the array, `Array.prototype.constructor` and `Array[Symbol.species]` are those of the start. `in` tests a present element directly.

Other designs: write the methods as natives (each callback then enters the interpreter again, which costs more than the loop), or an opcode for the length (a new instruction in
each `.length` site, also for other objects).

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base 7ea5feb8c. Instructions of the whole load, 3 runs, spread below 1 M.

| Page | before | after |
|---|---|---|
| `[1, 2].map(f)`, 400,000 times | 3,864 M | 2,064 M |
| `for (i < a.length) s += a[i]`, 400 x 1,000 | 322 M | 173 M |
| `for (i < a.length)` with no body, 400 x 1,000 | 271 M | 118 M |
| `map`, 400 x 1,000 elements | 553 M | 492 M |
| `filter`, the same | 597 M | 536 M |
| `reduce`, the same | 341 M | 280 M |
| `some`, the same | 348 M | 285 M |
| `find`, the same | 240 M | 248 M |
| `forEach`, the same | 183 M | 188 M |

The empty page is 50 M.

Cost rows against 2a9f7dc50 (`browser_load`, 16 rows): mean change +0.148% (glibc). One row is at the edge: `browser_load rel 10` +0.507% with glibc and +0.474% with jemalloc, so it is not over the rule.
No row of this set runs array methods over many elements.

## Checks

- `array_loop_tests.rs`: the length of each kind of object, `in` with each kind of index, `this` and the arguments of the callbacks, an array that changes in the loop, subclasses and changed species. The
  texts are from Chrome 159.
- All 1,209 tests of `bare-vex`.
