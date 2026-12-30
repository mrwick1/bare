# A property of a plain object is read by number or by text with no search for its name

`cache[1234]` on a plain object made the text `1234`, hashed it and searched two tables of names, at each read and each write. Bundles keep their modules in such objects, and stores keep their rows by id. A text key (`o[k]`) took the general path with all its checks. A sum as a key (`a[i + 1]`) left the main loop of the interpreter each time, also for plain arrays.

## Design

- A small table gives the name of a number. The low bits of the number are the place. It starts with 64 places and grows to 4,096 (64 KB) when two numbers want the same place. A collection empties it, so it keeps no name alive.
- A read of a plain object with a number or a known name goes through the shapes of the object and its prototypes directly. A getter, a proxy, a host object, a function or an array on the way takes the old path. A write to a property that the object has does the same.
- A read that finds nothing does not make a name any more.
- The main loop adds two whole numbers for a key itself.

Another design that we looked at: number keys of plain objects in an element list, as V8 has. It saves the shape lookup too, but each place that lists, freezes, copies or deletes properties needs a second case. This change gives most of the gain with no new object form.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of `bare-drive`, base 3ad9ea7cf with the direct element writes, 3 runs each, same value in all runs. Instructions in M, without those of the same page with no work.

| Script, 1,000,000 times | Before | After |
|---|---:|---:|
| `s += o[9]`, 2 properties | 946 | 392 (2.4x) |
| `s += o[(i & 4095) * 37 + 1000]`, 4,096 properties | 1,377 | 599 (2.3x) |
| `o[i & 63] = i` | 1,063 | 449 (2.4x) |
| `o[k] = (o[k] \|\| 0) + 1`, 1,000 keys | 2,064 | 856 (2.4x) |
| `s += o[a[i & 63]]`, text keys | 994 | 592 (1.7x) |
| `if (o[i & 1023] === undefined) s++` | 1,139 | 626 (1.8x) |
| `if ((i & 2047) in o) s++` | 1,182 | 776 (1.5x) |
| `s += a[(i & 31) + 1]`, an array | 484 | 324 (1.5x) |
| `o.hasOwnProperty(i & 2047)` | 2,030 | 1,798 (1.1x) |
| `o[i] = 1; delete o[i - 10]` | 2,904 | 2,964 (+2%) |

100 starts of a bundle with 2,000 modules by number, each read three times: 1,778 -> 1,235 (1.4x).

The 38 cost rows of `platform_load`, `browser_load`, `console_load` and `streams_load`: mean +0.06% (glibc), none over the rule under both allocators. The largest is `console_load flood 10` with +0.52%.

## Checks

- `index_name_tests.rs`: numbers that share a place, the largest index, deletes, prototypes that get and lose the key, getters, setters, proxies, typed arrays and text objects on the chain, frozen and sealed objects, functions, host-like objects, text keys, sums as keys, collections that drop names. Node gives the same answers for all cases.
- All pass under Miri. All tests of `bare-vex` pass.

Not tested: test262 (it runs on main after the merge).
