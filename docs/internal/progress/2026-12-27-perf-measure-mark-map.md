# `performance.measure` finds a mark in O(1)

## Problem
`performance.measure(name, markA, markB)` took the start of a mark by name: `time()` in `browser_perf.rs` scanned all kept entries from the
end. A page with N marks that measures between older marks costs N × N. Report: `~/.cache/10wh/hunt/w2-webapis/REPORT.md` section 3
(2,500 / 5,000 / 10,000 marks+measures: 31 / 90 / 463 ms).

## Design
A lookup by name reads the last 16 entries first. Most pages measure from a mark that they just made, so they never make the map.
When the mark is not there, the lookup uses the map.

`Dom::perf_marks`: `Option<HashMap<String, f64>>`, the start of the latest kept mark of each name.
- `None` until the first lookup that needs it. The lookup builds it with one pass over the entries (the last mark of a name wins). A page that
  makes marks and never measures by name pays nothing.
- `make` adds a mark to the map when it exists, and only when the entry is kept (the cap of 50,000 entries is the same as before).
- `clearMarks()` and `clearMarks(name)` set it to `None`. The next lookup builds it again. The clear is already one pass over the entries.
- `PerformanceTiming` names (time 0) and the empty names (`InvalidAccessError`) are handled before the lookup, as before.
- A measure is never in the map.
Rejected: update the map by name at a clear. A later mark of the same name could be hidden by an earlier one, and the rebuild is as cheap.

## Measure
Machine: archMachine (Ryzen 9 5900HX), shared with other builds. `bare --run` on a loopback page, instructions in user mode, 3 runs, median.
The spread is below 0.02% in each row. Old: 2b0c4784. New: this branch on main `a640203e`.
`p`: N marks, then N-1 measures between marks that follow each other. `m`: N times 2 marks and 1 measure between them. `s`: 2 marks, then N
measures from them.

| page | n | old (M) | new (M) | ratio |
|---|---|---|---|---|
| p | 100 | 7.0 | 6.9 | 1.02x |
| p | 2,500 | 229.5 | 65.4 | 3.5x |
| p | 10,000 | 4,061.5 | 248.3 | 16.4x |
| m | 100 | 7.7 | 7.7 | 1.00x |
| m | 2,500 | 88.8 | 89.1 | 1.00x |
| m | 10,000 | 344.3 | 345.8 | 1.00x |
| s | 100 | 5.7 | 5.7 | 0.99x |
| s | 2,500 | 59.0 | 36.1 | 1.6x |
| s | 10,000 | 522.8 | 131.2 | 4.0x |

- The cost of `p` is linear now: about 24 k instructions for each mark and measure.
- Without the read of the last 16 entries, `m` was 7% slower: each new mark put its name in the map.
- Wall time of `p` with 10,000 marks: 0.38 s before, 0.09 s after (shared machine, upper bound).
- Peak memory: at most 1.5 MB more at 10,000 marks (`p`).
- Not on this path: the network and the disk.

## Tests
`browser_perf_marks_tests.rs` (5 tests). They pass on the old code and on the new code: a measure by mark name (start, end, option object, number name),
the latest of several marks with one name (by order of creation, not by time), `clearMarks` with and without a name (then a mark made again),
`clearMeasures` and a clear of another name, a measure with the name of a mark, `PerformanceTiming` names, an empty name, a missing mark, 300
marks with measures, and the 50,000-entry cap. Also run: the other `browser_perf_*` tests.

## Not tested
- The wall time of a 10,000-mark page on a quota-limited CPU.
- A mark with a very long name (the map keeps a second copy of each name).
