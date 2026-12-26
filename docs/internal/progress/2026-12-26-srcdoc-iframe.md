# An iframe with `srcdoc` is a child page

An agent could not reach the content of an `<iframe srcdoc>`: the snapshot showed only the iframe line, with no frame name.

## What changed

- A `srcdoc` iframe loads and runs as a child page. `snapshot`, `find`, `read` and `act` work on it with `frame=`, with no change in the driver.
- `sandbox` counts for these frames: no script without `allow-scripts`, and an opaque origin without `allow-same-origin`.
- The rules and the known deviations are in `../decisions.md`, "An iframe with `srcdoc` is a child page (2026-12-26)".

## Tests

- `browser_child_srcdoc_tests.rs`: 5 tests. All 5 failed before the change and pass after it.
- `crates/mcp/tests/frames_srcdoc_tests.rs`: 1 test. An agent fills and clicks in a `srcdoc` form, and reads a sandboxed frame. It was not run against the old code.
- `browser_iframe_tests::only_frames_with_a_src_and_no_srcdoc_fetch_a_child_document` asserted that the script of a `srcdoc` frame does not run. It asserts now that it runs.

## Web platform tests

185 iframe tests (`html/semantics/embedded-content/the-iframe-element`, and the iframe tests of `dom` and `html/semantics/forms`), installed build against this change, one run each: 39 pass in both, and no pass is lost. 7 tests went from a timeout to a fail. The `srcdoc` tests still fail: they read `contentDocument`, which is `null` for a child page.

## Cost

`tools/js/cost_matrix.sh -g 'examples/(attr_load|browser_load|observer_load) '`, main 37b1c1b9 against this change, 3 runs of each row, x86_64 Linux: 26 rows, mean +0.069% (glibc). The largest is +0.502% (`observer_load raf 10`), and +0.231% under jemalloc. No row is over 0.5% under both allocators.

## Not tested

- Windows.
- A public site with a `srcdoc` form. `bot.sannysoft.com` gives the same result for its iframe and Chrome rows in the installed build and in this one.
