# `ReadableStreamDefaultReader.closed`

Issue #1453. Plane (a React page) reads `reader.closed` on load. bare threw `NotSupportedError`.

## What changed

- `closed` is a promise, for a stream made by script (`browser_streams.rs`) and for a response body (`browser_fetch.rs`).
- It resolves when the stream closes or is cancelled, before the pending reads settle. It rejects with the error of the stream, and with a `TypeError` after `releaseLock`.
- The promise is made on the first read of the property. A reader that never reads `closed` allocates no promise.
- A rejected `closed` does not cause `unhandledrejection`, as in the standard.
- A wrong `this` gives a rejected promise. It does not throw.

## Tests

`browser_streams_closed_tests.rs`: 7 tests. All 7 failed before the change and pass after it.

`browser_fetch_tests::failures_are_type_errors_with_fixed_text_and_clean_diagnostics` failed on main. It used zstd as an encoding that bare refuses, but bare decodes zstd now. The test uses `compress`.

## Cost

`tools/js/cost_matrix.sh -g 'streams_load|fetch_load'`, main 97738b89 against this change, 3 runs of each row, glibc, x86_64 Linux: 16 rows, mean +0.066%, largest +0.285% (`fetch_load iterate 10`). No row is over the 0.5% limit.

## Live check

The Plane login page (`pilot.qilinlab.com`), one load for each build: the installed build logged the `NotSupportedError`, the new build logged no console error.

## Not tested

- Windows.
- Web platform tests for streams.
