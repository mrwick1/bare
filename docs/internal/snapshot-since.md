# Snapshots that send only what changed

Status: design, 2026-12-02. Part 1 ships first. Parts 2 to 4 follow, one PR each.

## Problem

Measured on the MCP server:

- A repeat `snapshot` of an unchanged page sends the whole outline again (80 links: about 5 k chars).
- A `browser_act` that navigates returns the full outline of the new page: 7.8 k chars on Hacker News, 12.5 k on Wikipedia (cut by `max_chars`).
- The full interactive outline of a Wikipedia article is 75.7 k chars. 1,862 of its 2,126 lines are links.

An agent pays for these characters in every turn.

## Data that we reuse

All of it exists in `crates/drive/src/snap.rs`. No new state.

- `Refs.doc` (`dN`, never reused in a process) and `Refs.rev` (the count of full-page snapshots of this document). `doc_line()` prints them as `doc: d1 rev 7`.
- `Refs.last: Option<Seen>`: a hash of each element line and each text line of the last full snapshot. `format()` compares a row with it and sets `Row.changed`. `diff()` and `collapse()` keep the changed rows and the rows that hold them.
- `snapshot_inner` already gives `reset:` when a diff has no baseline (`document_changed`, `no_baseline`, `mode_changed`). `act` uses this path today.
- `Refs.mint()` gives a ref to every element row in `format()`, before any output is cut. A ref that the output does not show is valid anyway.
- `root` and `offset` already exist on `snapshot` (`ref_arg(args, "root")`, `budget()`). `max_chars` exists too.

## Part 1: `since`

Input: `snapshot since="d1:7"`. The value is the `doc: d1 rev 7` line of the last snapshot or act reply.

Only the last revision of a document has a baseline (`Refs.last`). So `since` is valid when its document is the current one and its revision is `Refs.rev`.

| Case | Output |
| --- | --- |
| Same document, last revision, nothing changed | `no change (d1 rev 8)` |
| Same document, last revision, changes | the act diff: changed lines (`*`) with their parents, `(N of M lines changed)`, `removed:`, `text:`, then `doc: d1 rev 8` |
| Another document | `reset: since d1:7 is from another document (this is d2); this is the full outline`, then the full outline with its header |
| Same document, older or unknown revision | `reset: since d1:7 is not the last revision (this is d1 rev 9); this is the full outline`, then the full outline |
| Baseline of another mode | the existing `reset: mode changed ...` |

Every reply names the revision to send next: the new `rev` is one more than `since`, because each snapshot is a revision. An unchanged page prints the new revision too, so the agent can chain `since` calls.

`since` with `root` or `offset` is an error: a diff covers the whole outline. A bad value (`7`, `d1`) is an error that names the format.

Windows: the same code. Nothing in this part touches the OS.

## Part 2: `root` and `max_chars`

`root` exists. Change: a cut outline ends with a line that names how to get the rest, for example `... 412 more lines: snapshot root=e910` (or `offset=N` when the cut is in a flat list). Today the cut line says `… N lines cut (eA–eB); use find or read an element, snapshot with root=REF, or snapshot with offset=N …`. Part 2 makes the line name one concrete call. Output stays inside `max_chars`, the cut line included.

## Part 3: fold runs of links

In the default interactive outline only, 8 or more consecutive sibling link rows (same depth, same parent, no other row between them) fold into one row:

`links x576 (first 3: "A", "B", "C") -> snapshot root=e910`

`e910` is the ref of the parent row (the list or the nav). The fold runs after `format()`, on `Vec<Row>`. All rows were minted by then, so each folded link keeps its ref: `act click ref=e915` works without showing the line. `Seen` still holds the hash of every folded row, so a diff after a fold sees a change inside a run. A changed row inside a run breaks the run: it shows as its own line and the fold counts the rest. `mode=all` and `root` do not fold: `snapshot root=e910` is how the agent opens a run.

## Part 4: navigation card

When `act` lands on a new document (`reset: document_changed`), or `open` takes its first snapshot (`snapshot: true`), the default output is a card, not the outline. `on_nav: "outline"` gives the old behavior. `on_nav` is a new argument of `act` and `open`; it defaults to `card`. The `snapshot` tool never gives a card: it is the call for the outline.

```
url: https://news.example/
title: News front page
doc: d2 rev 1
ready
landmarks: banner, navigation, main, complementary, contentinfo
headings: "Top stories", "More from World", "Sport", "Business" (+4 more)
counts: links 99, buttons 4
[e15] form "Site search": [e16] searchbox "Search the site", [e17] button "Search"
[e153] dialog "Cookie consent": [e154] button "Accept all", [e155] button "Reject"
snapshot for the full outline
```

The card reads the rows that `format()` built, so every ref in it is minted and valid in a following `act`. A landmark that occurs more than once shows as `navigation x2`. Headings with no name are left out, 4 are named, 40 characters each. Forms and dialogs show up to 4 fields each, up to 2 of each kind in all.

The card counts as the baseline of the next diff: all rows are marked as delivered. So `act` after it gives a diff, and `snapshot since=d2:1` gives `no change`. The outline is not read from the card; the agent calls `snapshot` for it, and that call carries no `*` marks.

An `act` that is the first observation of a page (no earlier snapshot, reset `no_baseline`) gives the card too. `on_nav: "outline"` or `diff: false` gives the outline.

## Not done here

`find` ranking, `diagnose` and `close` do not change.
