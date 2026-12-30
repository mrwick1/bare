# Vex: faster `length` reads and reads with many shapes (2026-12-30)

Steps E1 and E2 of `../design-jit.md`.

## Change

- E1. A site that read the `length` of an array or a string gets a flag (`Cache::len`). The loop then asks `Realm::fast_len` before the slow path.
- E2. A site with more than 4 shapes had no cache. `Realm::mega` is now a table of 1,024 entries by shape and name. It holds own data properties and prototype entries. An entry of a prototype uses the epoch of the shapes, as the site records do. A collection empties the table.

## Measurements

MacBook Pro M1 Pro, macOS 27.2, release build of main `48c56d441` and of this change. `/usr/bin/time -l`, minimum of 5 runs, 3 M turns of a loop, set-up subtracted. The numbers are for one turn of the whole loop.

| Loop body                              | Instructions before | After | Cycles before | After |
| -------------------------------------- | ------------------: | ----: | ------------: | ----: |
| `a.length`, array                      |                 296 |   257 |            58 |    53 |
| `a.length`, string                     |                 311 |   226 |            58 |    49 |
| `a.b`, one shape (control)             |                 207 |   207 |            48 |    48 |
| `os[i & 7].v`, 8 shapes, own           |                 753 |   480 |           132 |    88 |
| `os[i & 7].m`, 8 shapes, prototype     |                1008 |   544 |           170 |    97 |

`interp_load`, 1 M turns, minimum of 5 runs, instructions: `loopfn` +0.01%, `calls` −0.00%, `closures` +0.09%, `objects` +0.02%.

At the counts of a Teams load (design, section 3.1), these cycles give about 50 ms for each load (hypothesis). That is less than the 3% to 5% that the design expected.

The table uses about 56 KB for each realm, only when a site has more than 4 shapes.

## Tests

- New: `mega_read_tests.rs`, 5 tests, each also under constant collection.
- `t`: all pass but 5 tests of `reenter_depth_tests`. The same 5 fail on main `48c56d441` on the Mac (debug build). This change did not cause them.

## Not tested

- Teams itself with this change.
- Instruction counts on Linux: `perf` is locked on archMachine (`perf_event_paranoid` is 4).
- Miri on the rest of `interp_rt`: only the 5 new tests ran under it.
- test262.
