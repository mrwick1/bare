# snapshot link-run folding (part 3 of 4)

Design: `../snapshot-since.md`. Earlier parts: `2026-12-02-snapshot-since.md`, `2026-12-02-snapshot-bound.md`.

## What changed

- The default interactive outline folds 8 or more consecutive sibling links into one line: `links x300 (first 3: "A", "B", "C") -> snapshot root=e7`. `outline()` in `crates/drive/src/snap.rs` builds the lines after `format()`.
- A run needs a row with a ref above it (its `root`). A run with no such row stays in the outline, so every link stays reachable.
- A link that changed since the last snapshot is not part of a run: it shows as its own line with `*`.
- `root` and `mode=all` do not fold. `snapshot root=eN` is how the agent opens a run.
- Every folded link keeps its ref (`format()` mints all refs before the fold). A folded line counts as delivered for all its rows, so the next diff compares them with their real hashes.
- `act` diffs list rows, not lines, and do not fold.
- The tests of part 1 now use buttons, not links, for their 80-row list: links would fold.

## Measurements

Machine archMachine, debug build, over MCP stdio. Fixture: an article (h1, search form, h2, paragraph) and 6 `<nav><ul>` lists of 300 links each (1,800 links). One run (deterministic).

| | Chars of `snapshot` |
| --- | --- |
| before (main at 86f9b87c) | 74,275 |
| after | 1,153 (-98.4%) |

The brief names 75.7 k chars for the full Wikipedia outline.

## Cost gate

Same as parts 1 and 2: only `bare-drive` and `bare-mcp` change, and no row of `cost_rows.txt` runs them. No row was run.

## Tests

`cargo test -p bare-mcp --test snapshot_since_tests`: 11 tests. New: the fixture shrinks by at least 80% against the sum of its `root` views; a folded link's ref acts without a view; 7 links show and 8 fold; a changed link in a run shows alone; `root` and `mode=all` do not fold. All five failed before the change.

## Not tested

Windows run (no OS branch). Real Wikipedia (no network in the tests).
