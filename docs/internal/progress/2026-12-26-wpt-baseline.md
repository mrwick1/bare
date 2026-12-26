# WPT baseline

A fixed web-platform-tests selection, a pinned commit and a stored result. It is not a merge gate. It shows what Bare passes and what a change breaks.

## What it is

- Pin: WPT commit `632168c802cb34916c0400998424dbe0e4f65a9e` (`tools/wpt/PIN`). `tools/wpt/setup.sh` makes a sparse checkout in `~/.cache/wpt/src`.
- Selection: `dom`, `html/semantics/forms`, `css/selectors`, `css/css-cascade`, `css/css-shadow`, `shadow-dom`, `fetch/api`. `css/css-scoping` does not exist upstream any more. The spec is now `css/css-shadow`.
- Baseline: `tools/wpt/baseline.txt`, one sorted line `CLASS path # note` for each test.
- Build: `bare-drive` release at main `fc24c0f6` plus this change. Machine: AMD Ryzen 9 5900HX, 16 threads, shared with other jobs. Profile mode: memory.

## Result classes

- `PASS`: the harness and every subtest pass, or the reftest images match.
- `FAIL`: a subtest failed, the harness reported an error or timeout, or the reftest images differ. The note gives passed/all subtests. A test with 0 subtests is FAIL.
- `ERROR`: no result (crash, timeout or script abort).
- `UNKNOWN`: the page loads, but it is not a script test, a reftest or a crashtest. The old runner counted these as PASS. They are never a pass now.
- `CRASHTEST_OK`: a crashtest (`crashtests/` or `-crash.`) that loads. This is not a pass.
- `SKIP`: the harness lacks a server feature. The note gives the reason.
- `FLAKY`: the runs differ.

I checked the failed-subtest case with `dom/nodes/Node-appendChild.html`. It reports `FAIL 9/11 subtests`.

## Counts (2 runs, same build)

| Directory | Tests | PASS | FAIL | ERROR | UNKNOWN | CRASHTEST_OK | SKIP |
|---|---|---|---|---|---|---|---|
| dom | 852 | 224 | 400 | 34 | 27 | 44 | 123 |
| html/semantics/forms | 769 | 204 | 289 | 9 | 4 | 46 | 217 |
| css/selectors | 580 | 196 | 280 | 3 | 2 | 25 | 74 |
| css/css-cascade | 161 | 30 | 119 | 0 | 0 | 9 | 3 |
| css/css-shadow | 222 | 84 | 123 | 0 | 1 | 5 | 9 |
| shadow-dom | 450 | 63 | 153 | 6 | 0 | 49 | 179 |
| fetch/api | 201 | 28 | 51 | 0 | 5 | 5 | 112 |
| total | 3235 | 829 | 1415 | 52 | 39 | 183 | 717 |

Skips: 678 need a server feature (Python handlers, `testdriver.js`, hosts or ports), 26 need `.sub.` substitution, 11 need a `.headers` file, 2 are worker tests.

Time: 419 s for two full runs with 6 workers, so about 3.5 minutes for one run.

Flaky: none. All 3235 tests gave the same class in both runs. Two runs are a small sample, so a rare flake can still hide.

## How to run

```
tools/wpt/setup.sh
python3 tools/wpt/wpt_run.py target/release/bare-drive ~/.cache/wpt/src --select --workers 6 --runs 2 --store /tmp/new.txt
python3 tools/wpt/wpt_run.py compare tools/wpt/baseline.txt /tmp/new.txt     # prints LOST and GAINED
```

One part: `wpt_run.py BARE_DRIVE WPT GLOB --compare tools/wpt/baseline.txt` runs only the globs and compares them with the baseline. Tests in the baseline that the run did not include show as "not in the new run". `python3 tools/wpt/wpt_run_test.py` runs the unit tests.

## Found on the way

- Every test took 10 s when several `bare-drive` processes ran at the same time. The page had finished in about 15 ms, but `wait js` did not poll again until the next page timer, which is the 10 s harness timer. One process alone does not show it. `testharnessreport.js` now starts a 25 ms `setInterval` as a workaround. This is a bug in the driver, not fixed here (hypothesis: a missed wake-up in the wait loop).
- `bare-drive` writes the console only in `OUT/result.json`, not on stdout. The runner reads it there.

## Limits

- Reftests compare Bare with itself, not with Chrome. Two renders that are wrong in the same way pass. `<meta name=fuzzy>` is ignored.
- Only the base URL of a test runs. `<meta name=variant>` variants are not run. `.any.js` tests run in a window page only, not in workers.
- A skipped test is not a failure and not a pass. The skip regex is coarse: a test that mentions `.py` in a comment is skipped.
- Tests that need cross-origin hosts, HTTPS ports, WebDriver or server-side handlers are not measured. `fetch/api` is mostly skipped for this reason (112 of 201).
- A FAIL test with a harness timeout (status 2) took the full 10 s harness timer.
- The numbers hold for one machine under load. Counts do not depend on wall time, except for timeout cases.

## Not tested

- A run on an idle machine.
- A third run, or a run on another build, to find more flaky tests.
- That every SKIP reason is right: I read the counts, not each test.
