# A Blob loop asks for a collection

## Problem
A script that makes Blobs faster than the collector frees them ended the page with `Limit("web-objects")`.
`b = new Blob([b, chunk])` with 1 KB x 1,000 (1 MB in the end) was enough. The same loop with 64 KB x 100 died too.

## Cause
`browser_web.rs` `room()` counts each Blob byte until a collection drops the Blob (`forget`). Blob bytes are outside the JS heap, so the heap
never grows to its limit and the interpreter never collects in the loop. The old Blobs of the loop add up to 500 MB, and the limit is 256 MB.
`blob_ctor` copies all parts each time, so the real memory is held too, until the collection.

## Designs
- (a) Collect inside `room()` at the cap and check again. Rejected: no safe point. A native holds Rust locals and the interpreter holds
  values in its registers. Only `Browser::collect` (between tasks) and the `gate!` of an allocating op (`interp.rs`) may collect.
- (b) Parts shared by reference: a Blob is a tree or a list of `Arc` slices, flat at the first read, and a count of the bytes that are held
  once. It also removes the copies. Rejected for this change: every user of `BlobData.bytes` (fetch, XHR, FormData, IndexedDB,
  `structuredClone`, URLs) changes, `forget` has to count unique `Arc`s, and a plain list of parts grows by one part for each step
  (5,000 steps: about 200 MB of pointers). Medium risk. It is the only design that removes the O(n^2) copy.
- (c) Chosen. `new_blob_s` asks the heap for a collection at the next allocating op (`Heap::demand_task`: it sets the task limit to 0
  unless a native holds the collector). It asks when the Blob bytes pass `live + min(32 MiB, (256 MiB - live) / 2)`, where `live` is the
  count after the last collection (`forget`). A script that keeps its Blobs frees nothing, and `room()` ends it at 256 MiB as before.
  If no allocating op follows (or a native holds the collector), the result is the old limit error: the change cannot make it worse.
  No hot path changes: `task_due` stays as it was.

## Measurements
Machine: archMachine (Ryzen 9 5900HX), shared with other builds. release with symbols, loopback server, 3 runs per cell. Instruction spread 0 to 0.3%. Wall time ran while other agents built
(upper bound). `old` = commit 2b0c4784 binaries, `new` = this branch. Result: `size` of the final Blob.

| case | old | new instr | new wall | new RSS |
| --- | --- | --- | --- | --- |
| 1 KB x 100 (100 KB) | ok, 8 M, 104 ms, 23 MB | 8 M | 89 ms | 29 MB |
| 1 KB x 1,000 (1 MB) | `Limit("web-objects")`, 80 M, 368 ms, 288 MB | ok, size 1,024,000, 136 M | 223 ms | 70 MB |
| 1 KB x 5,000 (5 MB) | `Limit`, 80 M | ok, size 5,120,000, 3,495 M | 9-11 s | 106 MB |
| 64 KB x 50 (3.2 MB) | ok, 25 M, 174 ms, 103 MB | ok, 28 M | 163 ms | 71 MB |
| 64 KB x 500 (32 MB) | `Limit`, 76 M, 611 ms | ok, size 32,768,000, 2,799 M | 21-26 s | 196 MB |
| plain 1 KB | 6 M, 86 ms, 17 MB | 6 M | 97 ms | 20 MB |
| plain 10 MB | 9 M, 115 ms, 37 MB | 9 M | 135 ms | 40 MB |
| grow x200 then `slice`, `text()`, `arrayBuffer()`, `createObjectURL` | ok, 16 M, 95 ms | 16 M, same sizes | 112 ms | 41 MB |
| grow x200 then upload (`fetch` POST) | ok, 15 M, 107 ms, uploaded 204,800 | 15 M, uploaded 204,800 | 110 ms | 42 MB |
| keep 300 x 1 MB | `Limit`, 300 M | `Limit`, 301 M | 519 ms | 280 MB |
| make 400 x 1 MB, keep none | ok, 445 M | 445 M | 372 ms | 37 MB |

The page does not die any more, and the limit still ends a script that keeps 256 MB. The growing loop is still O(n^2) in copied bytes, so
5,000 steps and 32 MB finals are slow: the copy dominates (perf: `memmove` 18%, page faults and `realloc` of the copy; `parts()` builds a
`Vec` and `bytes.into()` copies it again into the `Arc`). Chrome shares the parts and needs 15 ms for the 64 KB x 50 case. Only design (b)
fixes that. The 1 KB x 100 RSS is 6 MB higher because the first collection now runs later in the loop (hypothesis: not measured).
Old device and huge input: not measured; the cost is the copy above.

## Tests
`browser_blob_collect_tests.rs` (6 tests): a growing Blob of 100 steps keeps every byte; `slice`, `text()`, `arrayBuffer()` and
`createObjectURL` of it; 1 KB x 1,000 does not end the page and its bytes are right; 64 KB x 100 and 600 x 1 MB that nothing keeps; 300 MB
that the script keeps still ends at `Limit("web-objects")`; a kept Blob and a Blob in a FormData survive the collections of a loop.
On the old code the two growing tests fail (`Limit`) and the other four pass. `browser_web_tests.rs` (including
`blobs_are_bounded_and_collected`): passes, except `navigator_has_the_fixed_chrome_like_values` (`'mediaDevices' in navigator` is true;
it fails alone, and nothing in this change touches `navigator`; not run on the old code).

## Not tested
Miri (no `unsafe` changed). The Vex micro rows (`interp_load`) and the `cost_rows.txt` rows: the change adds one cold method and no code
to `task_due` or `gate!`. A collection inside a nested script call (`hold_task` stops the request: the old limit applies there).
Workers and child frames (each has its own heap and its own `WState`; not run).
