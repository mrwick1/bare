# snapshot since (part 1 of 4)

Design: `../snapshot-since.md`.

## What changed

- `snapshot` takes `since: "d<doc>:<rev>"` (`crates/mcp/src/main.rs`, `snap::snapshot_since` in `crates/drive/src/snap.rs`).
- Same document and last revision: the act diff, or `no change (d1 rev N)` when nothing changed.
- Another document, or a revision that is not the last: the full outline after a `reset:` line that says why.
- `since` with `root` or `offset`, or a value that is not `d1:7`, is an error.

## Measurements

Machine archMachine, debug build, 80-link fixture (`<ul>` of 80 links, one heading, one button), one run (the output is deterministic).

| Call | Chars |
| --- | --- |
| first `snapshot` | 4,731 |
| repeat `snapshot` | 4,731 |
| repeat `snapshot since=d1:2` | 20 (`no change (d1 rev 3)`) |

The brief names 5,309 chars for its own 80-link page. This fixture has shorter names.

## Cost gate

No row of `tools/js/cost_rows.txt` runs `bare-drive` or `bare-mcp`. `cargo tree -e normal` shows no path from `bare-stress`, `bare-vex` or `bare` to either crate. This PR changes only those two crates. The rows cannot change, so none was run.

## Tests

`cargo test -p bare-mcp --test snapshot_since_tests`: 4 tests (unchanged, one text change, another document or revision, bad value).

## Not tested

Windows run of the new test (the code has no OS branch). A `since` after `act` with a diff of more than 20 changed lines.
