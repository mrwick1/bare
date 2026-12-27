# A long substring is a view of its parent string

Date: 2026-12-27. Branch: `perf/10wh-string-slice`. Base: `2b0c4784`.

## Problem

`s = s.substring(10)` copied the rest of the string each time. A tokenizer that eats its input from the front does this n times on a text of n units. The work is quadratic. Each copy also fills the heap and starts the garbage collector more often.

Real case: `marked.parse` on the `p_marked1` page. `slice`, `substring`, `substr` and the pieces that `match`, `exec`, `split` and `replace` give all went through the same copy.

## Cause (confirmed)

`Realm::substring` and `string_range` built a new flat string and copied the units. Nothing shared the parent. The cost of one cut was O(length of the result). A front-eating loop cut n/10 times on a result of about n units.

## Design

A new string layout `Layout::View` (code 5), 32 bytes: the 16-byte prefix, a pointer to a flat parent and the start offset (in units).

Rules:

- `Str::slice(heap, s, a, b)` makes a view only when the result has at least `VIEW_MIN` (1,024) units and is at least half of the flat parent. Other cuts copy, as before.
- The parent is always a flat OneByte string. A view of a view points to the flat parent of the first view, with the offsets added. A chain never grows.
- A TwoByte parent or a rope never gives a view. A view of a OneByte parent is always narrow, so equality, hash and `is_two_byte` keep their rule that a flat string has its narrowest form.
- Atoms, symbols and property keys stay flat: `atomize` copies a view.
- The half rule limits the memory. A view keeps a parent alive that is at most 2x its own size. A front-eating loop copies only log(n) times, about n units in total.

Collector:

- `Marker::cell` and `trace_cell` follow the one edge (the parent), like `Indirect`.
- `fix_children` fixes only the first word of a view. The offset word is not an address.
- A view is not a leaf and not a shared cell. A view may leave RAM; its edge is in the summary.
- The census counts a view as a string.

Complexity: a cut of a large string costs O(1) time and 32 bytes. A cut of a view costs O(1). A read through a view is one pointer add. A flat copy (`flatten`, `concat` of a long view) copies the units from the parent in `write_view`, a cold function.

## Options that I rejected

1. An offset on the string cell itself. Each string cell would get an offset word, and each read would add it. This makes every string 8 bytes larger and puts an add on every hot read (`chars`, `charCodeAt`, hash, compare), also for strings that are never cut. The view layout costs only for the strings that are views.
2. A rope that has an offset (a slice node: parent, start, length). A rope is flattened on first read. The flat copy would be the same copy that we want to avoid, and each flatten would hold the whole parent alive. A view is flat from the start: `chars()` gives the units without a copy.
3. Views for all sizes. A 20-unit view costs 32 bytes and keeps a parent alive. A copy of 20 units costs about the same. The 1,024 limit avoids pinning big parents for small pieces.

## Places that read string cells directly

I searched the whole workspace for `Layout::OneByte/TwoByte/Rope/Indirect` and for reads at `cell + 16` (`DATA`).

- `string.rs`: all data reads (`chars`, `write_leaf`, `write_view`, `new_in`). Only this file reads `DATA`.
- `gc.rs`: `trace_cell`, the evacuate fix arm: changed. `is_shared` and the mark-leaf test: not changed (a view is correctly not shared and not a leaf). `leaves_ram`: not changed.
- `heap.rs`: the atom check for cold blocks and the `pin` shared-atom check: not changed (a view is never an atom).
- `api.rs`: the census: changed.
- `cell.rs`: the layout code: changed.
- `regexp_rt.rs`: `Realm::substring` now calls `Str::slice`. `string_range` in `bi_string.rs` reaches it through this function.

All other code uses the `Str` API.

## Measurements

Machine: archMachine, shared with other builds. Metric: user instructions (`perf stat -e instructions:u`), 3 runs per row, spread under 0.1% unless noted. Builds: release, base `2b0c4784` and this branch.

Page `sub.html?op=OP&n=N` (the string has 10 * N units). Instructions in millions, wall time and peak RSS from the same runs:

| op | N | base | this branch | change | wall base / new |
|---|---|---|---|---|---|
| ctl (build only) | 5,000 | 10.4 | 10.4 | 0.0% | 0.04 / 0.04 s |
| sub (cut 10 from the front) | 5,000 | 153.5 | 16.6 | 9.2x less | 0.18 / 0.04 s |
| subrx (regex test, then cut) | 5,000 | 177.6 | 36.4 | 4.9x less | 0.21 / 0.05 s |
| slice (many short pieces) | 5,000 | 17.0 | 17.1 | +0.6% | 0.05 / 0.04 s |
| ctl | 20,000 | 23.3 | 23.3 | 0.0% | 0.04 / 0.04 s |
| sub | 20,000 | 1,412.4 | 48.4 | 29x less | 1.6 / 0.07 s |
| subrx | 20,000 | 1,592.1 | 126.6 | 12.6x less | 1.9 / 0.05 s |
| slice | 20,000 | 49.8 | 50.2 | +0.8% | 0.06 / 0.05 s |
| sub | 200,000 | 133,708 | 435.4 | 307x less | 141 / 0.12 s |

Peak RSS of `sub`: n=20,000 18 MB / 18 MB; n=200,000 33 MB / 31 MB. Spread of the instruction counts: under 0.05%.

Real case, `p_marked1.html?n=N` (marked.parse), this branch alone:

| N | base | this branch | change | RSS base / new |
|---|---|---|---|---|
| 200 | 1,794.8 | 1,605.8 | -10.5% | 32 / 31 MB |
| 800 | 18,309.5 | 16,537.4 | -9.7% | 40 / 38 MB |
| 3,200 (earlier build) | 260,778 | 236,861 | -9.2% | n/a |

The gain is small alone: `indexOf` copies its text, and that copy dominates. With a throwaway merge of `origin/perf/string-search` (discarded after the run), earlier build: N=200 702 M (search alone 889 M, base 1,795 M); N=800 2,428 M (4,194 M; 18,310 M); N=3,200 9,586 M (33,408 M; 260,778 M). That is 27x less than base and 3.5x less than the search PR alone at N=3,200. Peak RSS at N=3,200: base 46 MB, merged 50 MB.

Other pages (instructions in millions, 3 runs):

| page | base | this branch | change | RSS base / new |
|---|---|---|---|---|
| p_hljs | 2,950.9 | 2,045.6 | -30.7% | 28 / 36 MB |
| a_chart | 2,459.1 | 2,463.6 | +0.2% | 39 / 39 MB |
| a_typing | 20,070 | 19,981 | -0.4% | 37 / 38 MB |
| a_jq, a_lit, a_d3, a_pm, p_misc (earlier build) | | | -0.2% to +0.1% | |

Micro rows (`string_load`, `interp_load`, 3 runs, spread under 0.01%):

| row | base | this branch | change |
|---|---|---|---|
| string_load append 1000000 | 167.92 | 167.92 | 0.0% |
| string_load prepend 1000000 | 202.93 | 200.93 | -1.0% |
| string_load short 1000000 | 19.897 | 19.897 | 0.0% |
| string_load atom 1000000 | 242.28 | 240.28 | -0.8% |
| interp_load loopfn 1000000 | 281.39 | 277.39 | -1.4% |
| interp_load calls 500000 | 292.27 | 289.27 | -1.0% |
| interp_load fib 25 | 97.51 | 95.69 | -1.9% |
| interp_load closures 500000 | 975.16 | 975.71 | +0.06% |
| interp_load objects 500000 | 362.62 | 369.55 | +1.9% |

Not measured: the old-device run (CPU quota 25%) and a test262 run.

## Tests

- `string_view_tests.rs` (10): view or copy by the two rules; a view of a view points to the flat parent; TwoByte and rope parents give copies; equality, hash and flatten of a rope with a view leaf, also wide; `atomize` copies a view; pieces that live on do not keep a 1 MB parent alive; a view keeps its parent alive and stays under 2x; eating from the front copies a linear number of units; views and parents survive an evacuation (debug poison catches a missed fix-up).
- `views_in_every_holder_survive_many_evacuations` (also in `string_view_tests.rs`): rounds of random cuts in arrays, Map keys, closures, regex results and ropes. The collector moves the cells after each round, and each string is checked against sums that were taken before the cut. 40 rounds passed by hand; the test runs 6. With the fix-up of the parent word taken out, it fails in round 0.
- `string_view_diff_tests.rs` (9): JS differential tests. A view is compared with a reference string built from `String.fromCharCode` for `===`, `==`, compare, `charCodeAt`, `at`, `codePointAt`, `indexOf`, `lastIndexOf`, `includes`, `exec` with `lastIndex`, sticky regex, `match`, `search`, `split`, `replace`, Map, Set and object keys, case, trim, JSON, URI, normalize, concat, template and iteration. Each runs plain and with a GC trigger of 1,024. The 8 main tests also pass on the old code (a separate target dir), so the reference is the old behavior.
- `cell_tests.rs`: `View` in the header round-trip.
- `t`: ok. Wider filter `gc:: atoms:: heap_evac cell:: bi_string api_clone regexp_rt interp_tests`: 63 passed.

Miri (`cargo +nightly miri test -p bare-vex --lib`), run on the final `unsafe` code: `string::tests`, `string::int_concat` and `string::view_tests::{a_*, two*, pieces*, eating*}`: 24 passed, no undefined behavior, 724 s. Miri did not run: the 9 JS differential tests (the interpreter under Miri takes minutes for one small test; they are `ignore` under Miri) and `views_and_their_parents_survive_an_evacuation` (ignored under Miri).

## Cost gate

The rows above compare with `2b0c4784`, and the branch has a newer main in it. Measured again with both sides on main at 0401de7d (3 runs, spread under 0.01%, instructions in millions):

| row | main 0401de7d | this branch | change |
|---|---|---|---|
| interp_load loopfn 1000000 | 284.28 | 271.28 | -4.6% |
| interp_load calls 500000 | 295.67 | 288.17 | -2.5% |
| interp_load fib 25 | 98.16 | 97.43 | -0.7% |
| interp_load closures 500000 | 991.66 | 980.61 | -1.1% |
| interp_load objects 500000 | 378.46 | 369.96 | -2.2% |
| string_load append 1000000 | 167.86 | 168.86 | +0.6% |
| string_load short 1000000 | 19.73 | 19.74 | 0.0% |
| string_load atom 1000000 | 256.23 | 254.23 | -0.8% |

The +1.9% of `objects` came from newer commits of main, not from this change. The rows of `interp_load` do not use strings, so their gain is a hypothesis: another layout of the code.

Rows over the rule (+0.5%), for the owner's session to copy into the debt list:

- `string_load append 1000000`: +0.6% (one instruction for each append).
- `sub.html slice` (page row, many short pieces): +0.6% at n=5,000 and +0.8% at n=20,000. Each cut now makes one extra length test before the copy. This is not one of the `cost_rows.txt` rows.

Under both allocators: not measured. The change does not touch the allocator path, and the `string_load` rows were measured with `tcache_count=65535`.

## Real pages

19 pages of real libraries (React, Vue, Svelte, Preact, jQuery, Lit, D3, Chart.js, ProseMirror, CodeMirror, marked, highlight.js), base and this branch: the HTML of the finished page is the same on 16. On two it holds a random number or a time. On CodeMirror a cursor is at 38.609 px, before 38.600 px: a build of this change without the newer main gives 38.600, so that comes from main.

## Not tested

- test262: no checkout on this machine. This PR does not change `test262-js2-baseline.txt`.
- Miri on the JS differential tests and on the evacuation test.
- Network, slow-network and storage rows: not on this path.
- A TwoByte parent: no view, so a text with a character above U+00FF gets no gain.
- `rt.units(s)` still copies the whole text for `split`, `at`, `charAt`, `codePointAt`, `repeat`, `pad*`, case functions and `normalize`. These are quadratic in the same way when used in a front-eating loop. A follow-up can read through `chars()`.
- RSS can grow: a view keeps a parent of up to 2x its size alive.
