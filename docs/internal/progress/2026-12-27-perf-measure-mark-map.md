# `performance.measure` finds a mark in O(1)

## Problem
`performance.measure(name, markA, markB)` took the start of a mark by name: `time()` in `browser_perf.rs` scanned all kept entries from the
end. A page with N marks that measures between older marks costs N × N. Report: `~/.cache/10wh/hunt/w2-webapis/REPORT.md` section 3
(2,500 / 5,000 / 10,000 marks+measures: 31 / 90 / 463 ms).

## Design
`Dom::perf_marks`: `Option<HashMap<String, f64>>`, the start of the latest kept mark of each name.
- `None` until the first lookup by name. The lookup builds it with one pass over the entries (the last mark of a name wins). A page that
  makes marks and never measures by name pays nothing.
- `make` adds a mark to the map when it exists, and only when the entry is kept (the cap of 50,000 entries is the same as before).
- `clearMarks()` and `clearMarks(name)` set it to `None`. The next lookup builds it again. The clear is already one pass over the entries.
- `PerformanceTiming` names (time 0) and the empty names (`InvalidAccessError`) are handled before the lookup, as before.
- A measure is never in the map.
Rejected: update the map by name at a clear. A later mark of the same name could be hidden by an earlier one, and the rebuild is as cheap.

## Measure
Same machine, method and old binary as `2026-12-27-rule-style-lazy-publish.md` (3 runs, median; spread = (max-min)/median).
`p`: the page of the report (N marks, then N-1 measures between consecutive marks, so each lookup scans far). `m`: N times (2 marks, 1 measure
between them): the lookup is at the end of the list, so the old scan was O(1) already. `s`: 2 marks, then N measures from them.
Pages and numbers: `~/.cache/10wh/fix/perf-measure/`.

| page | n | old instr (M) | spread | new instr (M) | spread | old wall s | new wall s | old RSS MB | new RSS MB | ratio |
|---|---|---|---|---|---|---|---|---|---|---|
| load | 1 | 4.2 | 0.05% | 4.2 | 0.03% | 0.00 | 0.01 | 15.6 | 16.0 | 1.00x |
| p | 1 | 4.5 | 0.04% | 4.5 | 0.10% | 0.01 | 0.00 | 15.7 | 16.0 | 1.00x |
| p | 10 | 4.7 | 0.00% | 4.7 | 0.02% | 0.02 | 0.00 | 15.6 | 16.0 | 1.00x |
| p | 100 | 7.0 | 0.07% | 6.8 | 0.02% | 0.02 | 0.00 | 15.9 | 16.2 | 1.03x |
| p | 2500 | 229.7 | 0.00% | 64.4 | 0.01% | 0.06 | 0.02 | 17.8 | 18.2 | 3.57x |
| p | 5000 | 953.0 | 0.00% | 126.6 | 0.00% | 0.21 | 0.04 | 18.4 | 19.1 | 7.53x |
| p | 10000 | 4077.7 | 0.00% | 244.3 | 0.00% | 0.62 | 0.07 | 22.5 | 23.6 | 16.69x |
| m | 1 | 4.5 | 0.03% | 4.5 | 0.01% | 0.00 | 0.01 | 15.8 | 16.1 | 1.00x |
| m | 10 | 4.8 | 0.03% | 4.8 | 0.01% | 0.00 | 0.01 | 15.9 | 16.1 | 0.99x |
| m | 100 | 7.7 | 0.02% | 8.0 | 0.01% | 0.00 | 0.01 | 16.0 | 16.2 | 0.97x |
| m | 2500 | 88.8 | 0.00% | 95.1 | 0.01% | 0.03 | 0.04 | 18.4 | 19.0 | 0.93x |
| m | 5000 | 169.1 | 0.00% | 181.7 | 0.01% | 0.07 | 0.08 | 20.2 | 21.4 | 0.93x |
| m | 10000 | 344.3 | 0.00% | 369.4 | 0.01% | 0.14 | 0.16 | 26.5 | 28.5 | 0.93x |
| s | 1 | 4.5 | 0.02% | 4.5 | 0.01% | 0.01 | 0.16 | 15.8 | 16.0 | 1.00x |
| s | 10 | 4.6 | 0.04% | 4.6 | 0.05% | 0.01 | 0.03 | 15.9 | 16.2 | 1.00x |
| s | 100 | 5.7 | 0.03% | 5.7 | 0.02% | 0.02 | 0.01 | 15.9 | 16.2 | 1.00x |
| s | 2500 | 59.0 | 0.00% | 35.1 | 0.00% | 0.11 | 0.02 | 16.5 | 16.9 | 1.68x |
| s | 5000 | 162.6 | 0.00% | 64.7 | 0.00% | 0.08 | 0.02 | 17.6 | 17.8 | 2.51x |
| s | 10000 | 522.8 | 0.00% | 127.1 | 0.00% | 0.12 | 0.03 | 18.6 | 18.7 | 4.11x |

- Realistic row (`p`): 3.6x at 2,500 marks, 7.5x at 5,000, 16.7x at 10,000. The new cost is linear (about 24 k instructions per mark+measure).
- Small input: 1, 10 and 100 marks are the same within 3%.
- `m` is 7% slower (25 M instructions at 10,000 pairs, about 1.2 k per mark): once the map exists, each mark inserts its name (a string copy and a hash).
  The old code paid nothing for a mark. A page that only makes marks stays at 0%.
- Peak RSS: +0.4 to +2 MB at 10,000 pairs (28.5 MB against 26.5 MB in `m`). 
- Not on this path: slow network, dropped connection, storage. Old device and CPU quota: not run (the cost is a few hundred ms at most).

## Tests
`browser_perf_marks_tests.rs` (5 tests). They pass on the old code and on the new code: a measure by mark name (start, end, option object, number name),
the latest of several marks with one name (by order of creation, not by time), `clearMarks` with and without a name (then a mark made again),
`clearMeasures` and a clear of another name, a measure with the name of a mark, `PerformanceTiming` names, an empty name, a missing mark, 300
marks with measures, and the 50,000-entry cap. Also run: the other `browser_perf_*` tests.

## Not tested
- The wall time of a 10,000-mark page on a quota-limited CPU.
- A mark with a very long name (the map keeps a second copy of each name).
