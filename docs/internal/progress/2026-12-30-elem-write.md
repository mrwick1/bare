# An array element is written with no lookup

`a[i] = v` had no direct path in the interpreter: each write went through the general property write, with a check of the key, the host and the prototype chain. A call of a built-in function looked up the function three times.

## Design

- A write to an element that a plain array has goes to its place. The next element and a hole need one more check: the array has the usual prototype, and no prototype has an index (the check that `push` had).
- A typed array has a direct path for a read and a write with a whole number.
- The call of a built-in function finds its index once and passes it on.
- The new paths are functions out of line. As code in the loop of the interpreter they made each plain loop 3% to 7% slower.

Another design that we looked at: a cache of the array kind at each site, as V8 has. The flags of the array give the same answer with one load.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of `bare-drive`, base 3ad9ea7cf, 3 runs each, same value in all runs. Instructions in M, without those of the same page with no work.

| Script | Before | After |
|---|---:|---:|
| 1,000,000 x `r[j] = j` | 600 | 398 (1.5x) |
| 1,000,000 x `r.push(j)` | 721 | 604 (1.2x) |
| 100 sorts of 1,000 numbers with a function | 1,442 | 1,228 (1.2x) |
| `map` of 1,000,000 elements | 1,217 | 1,117 (1.1x) |
| `filter` that keeps all of 1,000,000 | 1,303 | 1,152 (1.1x) |
| 1,000,000 x `t.charCodeAt(i)` | 975 | 861 (1.1x) |
| `forEach` of 1,000,000 elements | 469 | 479 (+2%) |
| 1,000,000 x `s += i` | 150 | 151 (+1%) |

Cost rows (38 rows: `platform_load`, `browser_load`, `console_load`, `streams_load`): none over the rule, mean -1.4% under glibc. Jemalloc was not run, because it runs only for a row that is over. `console_load flood 10` -6.8%, `streams_load flow 10` -3.1%, `many 10` -2.2%, `pending 10` -2.3%.

## Checks

- `elem_write_tests.rs`: writes, appends, holes, an index on a prototype before and after the first write, frozen, sealed and fixed arrays, a read-only length, the arguments object, typed arrays with all kinds of values, built-in functions by all kinds of calls, collections during the growth. Node gives the same answers for the cases.
- All pass under Miri. All tests of `bare-vex` pass.

Not tested: test262 (it runs on main after the merge).
