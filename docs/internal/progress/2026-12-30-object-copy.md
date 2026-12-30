# `{...o}` and `Object.assign` copy by a plan of the two shapes

A copy of a small object read the key list, then looked up and added each key: about 4,000 instructions for `{...o}` with five keys and 10,000 for `Object.assign({}, o)`. State libraries do this at each
change.

## Design

- `copy_plan.rs`: for two plain objects the result depends on the two shapes only. The second time that a pair is seen, the realm keeps the result shape and the slot pairs. A copy is then one
  shape change and one move for each value.
- The realm keeps 64 plans in a table with one place for each pair. All are dropped when a shape was freed, because its ID can be used again.
- `Object.assign` writes with `Set`, so a setter or a read-only property on the target or on `Object.prototype` must be seen. Such a plan holds for one `proto_epoch`, which each change of a prototype moves.
- Proxies, host objects, arrays, dictionary objects, accessors and frozen targets take the old steps.

Another design that we looked at: a cache at each site in the bytecode. It is faster for one shape, but `Object.assign` is a native function with no site, and most sites are cold.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of `bare-drive`, base 2e7173c0c, 3 runs each, medians (spread at most 1 M; 5 M for the last row). Instructions in M, without
those of the same page with no loop.

| Script | Before | After |
|---|---:|---:|
| 20,000 x `Object.assign({}, o)` | 217 | 32 (6.8x) |
| 20,000 x `Object.assign({}, defaults, { b: 5 })` | 220 | 30 (7.3x) |
| 20,000 x `{...o}` | 85 | 26 (3.3x) |
| 20,000 x `{...o, v: 1, z: 2}` | 97 | 38 (2.6x) |
| 2,000 x `{...o, [new key]: 1}` | 14 | 7 |
| 2,000 x copy of an object with a new shape | 12 | 8 |
| 60 x 300 shapes, one copy each | 31 | 27 |
| `s = {...s, [key]: i}` to 300 keys | 32 | 31 |

Cost rows (`browser_load`, `console_load`, `platform_load`, 30 rows): none over the rule, mean -0.002% under glibc. Jemalloc was not run, because it runs only for a row that is over.

## Checks

- `copy_plan_tests.rs`, each case four times so that the first copy, the one that makes the plan and the ones that use it agree: order, symbols, index keys, frozen and non-enumerable properties, getters;
  6,000 random pairs to 134 keys; setters and read-only properties on the target and on `Object.prototype`, also when they come after the plan; an own `__proto__` key; proxies; 60,000 copies with collections between them.
- One case was wrong in the first version: `Object.assign` to a non-enumerable property made it enumerable. The test for it is in the file.
- All 1,218 tests of `bare-vex` pass. Four of the six new tests pass under Miri; the other two were not run there.

Not tested: test262 (it runs on main after the merge).
