# A site keeps the address of a `let` or `const` of another script

A function that reads a top-level `let`, `const` or `class` of another script found the name in a hash table at each read: about 430 instructions more than for a `var`. Pages with classic scripts keep their settings and
shared state in such names.

## Design

- The cache of a global site already held the address of a slot of the global object. It now also holds the address of the slot of a global lexical binding, in the context of its script.
- The entry is made only after a read or a write that worked. A binding in its dead zone and an assignment to a `const` make none.
- A new binding changes the tag of all global sites, as before. A collection that moves cells changes it too when the realm has such bindings.

Another design that we looked at: a faster hash for the table. It still costs a lookup at each read, and the site has room for the address.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of `bare-drive`, base 31abee118, 3 runs each, same value in all runs. Instructions in M, without those of the same page with no loop. `L` is a string of
another script.

| Script | Before | After |
|---|---:|---:|
| 1,000,000 x `s += L.charCodeAt(i % 1000)` | 1,402 | 975 (1.4x) |
| 1,000,000 x `if (L[i % 1000] === 'o') s++` | 1,469 | 1,042 (1.4x) |

Cost rows (`browser_load`, `console_load`, `platform_load`, 30 rows): none over the rule, mean 0.000% under glibc. Jemalloc was not run, because it runs only for a row that is over.

## Checks

- `global_let_tests.rs`: reads and writes from another script in a loop, a `const` that a function reads and tries to write, the dead zone, a property of the global object with the same name, collections that move cells.
- All five pass under Miri. All tests of `bare-vex` pass.

Not tested: test262 (it runs on main after the merge).
