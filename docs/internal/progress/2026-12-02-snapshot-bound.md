# snapshot root and max_chars (part 2 of 4)

Design: `../snapshot-since.md`. Part 1: `2026-12-02-snapshot-since.md`.

## What changed

- `root` already exists on `snapshot` (outline of one element) and so does `max_chars`. They are reused.
- `max_chars` now bounds the whole reply. The header (`url`, `title`, `doc`) and the `reset:` line used to come on top of it: `max_chars: 1000` gave 1,024 chars, `max_chars: 500` with `root` gave 509.
- The cut line names the calls that give the rest: `… 103 lines cut (e16–e118); use snapshot root=e3, or snapshot offset=15 …`. `root` is the ref of the row that holds the first cut line (the nearest row above it with a lower indent that has a ref). A flat outline has no such row: the line gives `snapshot offset=N` only. The old text said `find or read an element, snapshot with root=REF, ...` with no real ref.
- Code: `budget()` and `snapshot_inner` in `crates/drive/src/snap.rs`; the schema text in `crates/mcp/src/main.rs`.

## Measurements

Machine archMachine, debug build, 120 buttons in a `<ul>`, one run (deterministic).

| max_chars | reply chars before | reply chars after |
| --- | --- | --- |
| 1000 | 1,024 | 936 |
| 400 (test) | 424 | within 400 |

## Cost gate

Same as part 1: only `bare-drive` and `bare-mcp` change, and no row of `cost_rows.txt` runs them (`cargo tree -e normal` shows no path from `bare-stress`, `bare-vex` or `bare`). No row was run.

## Tests

`cargo test -p bare-mcp --test snapshot_since_tests`: 6 tests (4 from part 1, 2 new: the reply stays within `max_chars` at 400, 1000 and 3000; the `root` and `offset` calls of the cut line reach the cut buttons, and `root` obeys `max_chars`). Both new tests failed before the change.

## Not tested

Windows run (no OS branch). A `max_chars` smaller than the header: the reply is then the header and the cut line, and can exceed `max_chars`.
