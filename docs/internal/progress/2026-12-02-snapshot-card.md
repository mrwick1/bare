# snapshot navigation card (part 4 of 4)

Design: `../snapshot-since.md`. Earlier parts: `2026-12-02-snapshot-since.md`, `2026-12-02-snapshot-bound.md`, `2026-12-02-snapshot-fold.md`.

## What changed

- `act` that lands on a new document (reset `document_changed`) returns a card, not the outline (not with `diff: false`, which asks for the outline). `open` with `snapshot: true` returns a card too. New argument `on_nav: "card" | "outline"` on both, default `card`. `snapshot` never gives a card.
- The card (`nav_card` in `crates/drive/src/snap.rs`): url, title, doc line, readiness, landmarks, the first 4 named headings, counts of links and buttons, forms and dialogs with their fields (refs), and the hint `snapshot for the full outline`.
- The card is the baseline of the next diff. `act` after it gives a diff, `snapshot since=...` gives `no change`, and a full `snapshot` has no `*` marks.
- An `act` with no earlier snapshot in the session (reset `no_baseline`) keeps the outline.
- Existing tests that read the outline after `open` or a navigating `act` now ask for `on_nav: outline`.

## Measurements

Machine archMachine, debug build, over MCP stdio. Fixture: a news front page (banner with 2 forms, 8 nav links, 30 stories with 2 links each, sidebar, footer of 20 links, cookie dialog; 99 links). `act goto` from a small page. One run (deterministic).

| | Chars of the `act` reply |
| --- | --- |
| before (main at 86f9b87c, outline with the part 3 fold) | 4,869 |
| after (card) | 594 |
| after, `on_nav: outline` | 4,869 |

The brief names 7.8 k (Hacker News) to 12.5 k (Wikipedia, cut) for the old reply.

## Cost gate

Same as parts 1 to 3: only `bare-drive` and `bare-mcp` change, and no row of `cost_rows.txt` runs them. No row was run.

## Tests

`cargo test -p bare-mcp --test snapshot_since_tests`: 16 tests. New in this part: a navigating act is at most 600 chars with all card parts; card refs (fill, click) act without a snapshot; `on_nav: outline` gives the outline and the card is a baseline; a non-navigating act still gives a diff; `open` gives a card unless `on_nav` is `outline`. The tests failed before the change.

## Not tested

Windows run (no OS branch). Real sites. A card for a page with very long titles or URLs (the card has no cap on those two lines; its other lines are capped).
