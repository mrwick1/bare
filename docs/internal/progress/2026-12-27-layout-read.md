# The engine reads the layout of a cell with no check

A fix for rows that grew after #1523 (views of long strings).

## The problem

The cost matrix after the first merges of the day showed five JS rows over the rule. A count at each merge gave #1523 as the cause: `js2_gen_load next` +1.3%, `session_load heavy` +1.0%, `observer_load raf` +0.9%, `js2_promise_load then` +0.8%, `web_apis_load base64` +0.8%.

These rows cut no string. Exact counts for each function (callgrind) put the growth in `Vm::exec`, whose source did not change. #1523 added one layout code, and `Layout::from_code` is inlined at many places in that loop. Hypothesis: the longer list of codes gave the loop another register plan. A read of a view moved out of line changed nothing.

## The change

- `Layout::from_code` had a check for a code that no header can hold, and a jump to a panic. A header gets its code from a `Layout` only: the fields of `CellHeader` are private. The read is now a `transmute` with a `debug_assert`. The check is gone from release builds.
- `Realm::function` is always inlined, and its rare part (`function_other`) is out of line. Without this, the compiler took the whole function out of the loop, and `fib` cost 3% more.

## Cost

Exact instructions (callgrind, one run for each cell: the count does not change between runs), in millions. The change was put on #1523 alone, so nothing else differs. Machine: archMachine (Ryzen 9 5900HX).

| Row | Before #1523 | #1523 | This change | Against #1523 |
|---|---|---|---|---|
| js2_gen_load next 100000 | 178.74 | 181.17 | 177.03 | -2.3% |
| js2_promise_load then 100000 | 167.46 | 168.88 | 162.19 | -4.0% |
| web_apis_load base64 1 | 215.19 | 216.93 | 206.98 | -4.6% |
| interp_load loopfn 1000000 | 281.45 | 277.45 | 264.44 | -4.7% |
| interp_load objects 500000 | 362.68 | 369.61 | 327.66 | -11.4% |
| interp_load fib 25 | 97.57 | 95.75 | 95.74 | 0.0% |
| interp_load calls 500000 | 292.34 | 289.34 | 280.33 | -3.1% |
| interp_load closures 500000 | 977.35 | 977.90 | 937.56 | -4.1% |

## Tests

- 224 tests of the engine modules that read a header (`cell`, `gc`, `string`, `object`, `shapes`, `blob`, `atoms` and the interpreter) pass.
- Miri: 94 tests of `cell`, `gc`, `string`, `object`, `shapes` and `atoms` pass, 2 are ignored. The longer `string_view_diff` and search tests are not in this run: they did not end in 25 minutes.
- test262 with debug assertions on, so each read of a layout checks its code: 31,409 pass, 429 fail, 8,028 skipped, and the assertion never failed. Before the merges of the day: 31,408, 430, 8,028. The one change is `Script_Extensions_-_Samaritan.js`, a slow test (hypothesis: it met its time limit in the older run).

## Not tested

The whole cost matrix on this branch, and architectures other than x86-64.
