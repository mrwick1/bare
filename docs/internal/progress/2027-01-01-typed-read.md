# An element of a typed array is read and written in one step

`a[i]` of a typed array went through the general path of host-like objects: make a key, find the kind, check the buffer, make a value. Code for particles, charts, audio and images does this millions of times. On docker.com it was 57% of the CPU time of the page.

Now `quick_element` and the write path ask the typed array first (`typed_get_quick`, `typed_set_quick`). The quick path serves an index in range, a buffer in the heap of the engine (not shared, not detached, not immutable for a write) and a number. Big integers, half floats (read only) and all else go the old way.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Instructions for one pass of a loop, loop cost included (96).

| Loop | before | after |
|---|---|---|
| read `Float32Array` | 477 | 377 |
| read `Float64Array` | 473 | 376 |
| read `Uint8Array` | 475 | 347 |
| write `Float32Array` | 577 | 379 |
| write `Float64Array` | 572 | 375 |
| write `Uint8Array` | 567 | 366 |
| a plain array | same | same |

`interp_load` has the same cost: loopfn, calls, fib, closures and objects move by at most 0.006%.

docker.com, `bare-mcp`, wall time in ms, 3 visits each: first screenshot 10,080 to 10,099 before, 1,051 to 1,060 after. Its animation frames are now shorter, so its child frame gets a turn. (#1728 makes that turn sure.)

## Checks

- `bi_typed_quick_tests.rs` compares each answer with `Reflect.get` and `Reflect.set`, which take all the steps: each kind at each offset, values at the edge of each kind, an index out of range, buffers that are resized, detached or immutable, and a write whose value has a `valueOf`.
- All 1,293 tests of `bare-vex` pass. Four errors put in by hand were each found by the tests.
- The change adds no `unsafe` block. Miri finds no fault in the three new tests.
