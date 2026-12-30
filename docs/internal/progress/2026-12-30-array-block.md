# Array spread, `fill` and `reverse` copy one block

`[...list, x]`, `new Array(n).fill(0)`, `list.reverse()` and `Math.max(...list)` did one full property step for each element: read or write by index, with the checks for holes, setters and
prototypes each time. For a plain array these checks have the same answer for all elements.

## Design

- `Obj::append_block` adds a slice to a dense array in one copy. A spread uses it.
- `Realm::iter_values` and the arguments of a spread call copy the stored elements when there is no hole.
- `fill` and `reverse` write the stored elements directly when the array is a real one that is not frozen, and (for `fill`) when no prototype has an index. Else the old steps run.
- `fill` of the whole of `new Array(n)` makes room once. A small part of a very long array makes no room for the rest.

Another design that we looked at: arrays that share their elements until a write. Each write would then need a check, and a spread that adds an element would copy all the same.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of `bare-drive`, base 2e7173c0c, 3 runs each, medians (spread at most 1 M). Instructions in M, without those of the same
page with no loop.

| Script | Before | After |
|---|---:|---:|
| 200 x `new Array(20000).fill(0)` | 2,503 | 73 (34x) |
| 201 x `reverse()` of 20,000 | 1,239 | 28 (44x) |
| 200 x `[...list, 1]` of 20,000 | 1,032 | 96 (11x) |
| 3,000 x `s = [...s, i]` | 1,965 | 406 (5x) |
| 200 x `Math.max(...list)` of 20,000 | 1,441 | 347 (4x) |
| 200 x `push(...part)` of 5,000 | 1,081 | 761 |
| 50,000 x `new Array(4).fill(0)` | 183 | 96 |
| 50,000 x `[1, 2, 3].reverse()` | 63 | 34 |
| 50,000 x `[...[1, 2, 3], 4]` | 63 | 53 |

The 30 cost rows of `browser_load`, `console_load` and `platform_load` ran under glibc: none is over (jemalloc runs only for a row that is over).

## Checks

- `bi_array_block_tests.rs`: random arrays (dense, with holes, sparse) against the plain steps, with and without an index on `Array.prototype` or `Object.prototype`; frozen and sealed arrays; a getter at an
  index; an argument that changes the length; array-likes, `arguments` and a subclass; 100,000 elements and a small part of an array of 1e8.
- All tests of `bare-vex` pass. Miri runs five of the six new tests with no error (the sixth is too long for it).

Not tested: test262 (it runs on main after the merge).
