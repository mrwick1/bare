# Texts that a script in the head writes keep their order

2026-12-27. Branch `fix/head-write-order`, base `e72269d89`.

## What changed

A script in the `head` calls `document.write` more than once, and the page has no body content yet. Bare put the first text after all the others. Chrome keeps the order.

The place for the next text was "before the first child of the body". With an empty body there is no such child, so each new text looked for the first child again and went before the first text. Now the loader keeps the body itself as the place.

## Checks

- New test: `writes_into_an_empty_body_keep_their_order`. The same page in Bare before the fix gave the order 2, 3, 1.
- The other two tests of `browser_loader_write_tests.rs` pass.

Cost: not measured. The code runs only when a script calls `document.write`.

Not tested: a script that removes the body between two writes.
