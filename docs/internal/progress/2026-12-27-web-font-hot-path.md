# The cost of web fonts on pages that have none

Follows `2026-12-26-web-fonts-layout.md`, which left about 50 layout rows over the +0.5% rule.

`Metrics::of` got its web result from a call that returns a `Metrics` in memory. So the compiler kept the whole struct in memory for each
caller, and worked out the face of the text also where only the line height is used. Now the call returns the ascent and the descent as a
pair, in registers. `Face::of` and `Metrics::of` test for web fonts before they read the style.

180 rows of `cost_matrix.sh -g 'bare-stress run'`, against `c7c6f77b` (the commit before web fonts), archMachine:

| | before this fix | after |
| --- | --- | --- |
| rows over +0.5% (glibc and jemalloc) | 50 | 29 |
| mean, glibc | +0.17% | +0.06% |
| `inline-pre-lines` 200000 | +2.3% | under the rule |
| worst row | +2.3% | +0.76% (`inline-many-spans` 200000) |

callgrind on `inline-many-spans` and `table-many-rows` shows the rest in small parts in four functions, some of them up and some down.
There is no single cause left. The rows were not measured at `codegen-units=1`.
