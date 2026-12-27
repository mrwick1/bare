# `appendData` grows the text in place

Part of the DOM growth hunt (`~/.cache/10wh/hunt/w2-dom/REPORT.md`, section 4). Base: `2b0c4784`.

## Problem

`text.appendData(x)` n times costs O(n²) time and memory. 10,000 appends of 10 bytes: 22.5 G instructions and 493 MB peak RSS. 40,000 appends:
193 G instructions, 31 s and 4.1 GB. A chat page that streams an answer, a log view and a terminal do this.

## Cause

Each call did four full copies of the text: `data_of` cloned it, `replace` made a UTF-16 `Vec`, joined the pieces and converted back, and `set_text`
pushed a new copy at the end of the text buffer. The old bytes stayed there until a rebuild. The UTF-16 length came from a scan of the text.

## Design

`Document::append_text_data` (`crates/html/src/dom/append.rs`):

- A node whose text ends at the end of the buffer grows in place (`push_str`).
- Another node moves once to the end with room after it (`NUL` bytes) as long as its text, when its text has 64 bytes or more. Later appends fill
  the room. A full room means a move with a room of twice the size. So the copies add up to a geometric series, also when several nodes grow in
  turns. The room and the old copies count as dead text (`dead_text`), and are less than four times the live text. A rebuild (`rebuild_lists`)
  drops them and clears the table.
- `Document::grow` keeps the UTF-16 length of the node and the end of its room, for the span `(start, len)` it was made for. A span that
  `set_text` replaced does not match, so the entry is made again. The first append scans the text once. A span never changes after it is made,
  except for the room after it, so the old span of a `Change::Text` still reads the old text.
- `browser_chardata::edit` takes the fast path when the offset is the length (`appendData`, and `insertData`, `replaceData` at the end). The other
  edits copy the text as before.

Rejected: a rope or a gap buffer for every text node. It changes every reader of `Document::text`, which returns `&str`.
Also rejected: a `Vec<u8>` per growing node. It costs a heap block per node and still needs the length in units.

## Measurements

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Instructions of user space, 3 runs per cell (spread under 0.2%, the table gives the median), page
`~/.cache/10wh/fix/dom-growth/d.html`, base binary `~/.cache/10wh/bin/bare`.

| Case | Before | After | |
|---|---|---|---|
| `appendData` n=10 | 5.7 M | 5.6 M | small input: not slower |
| n=2,500 | 1,425 M | 12.5 M | 114x |
| n=10,000 | 22,521 M, 493 MB RSS, 2.3 s | 33.3 M, 16.3 MB, under 10 ms | 676x |
| n=40,000 | 193 G, 4.1 GB RSS, 31 s (1 run) | 116 M, 16.8 MB | 1,660x |
| n=100,000 | not run | 282 M, 17.3 MB | linear |
| control `s +=` n=10,000 | 12.6 M | 12.6 M | |
| REALISTIC chat: 2,000 tokens into one node, `offsetHeight` every 20 | 526.6 M, 27.3 MB | 66.8 M, 18.0 MB | 7.9x |
| chat, 20 tokens | 7.3 M | 7.2 M | |
| chat, 10,000 tokens | 12,553 M, 256 MB | 1,272 M, 18.1 MB | 9.9x |

Old device (`CPUQuota=25%`, wall, 1 run): chat 2,000 0.21 s to 0.01 s. `appendData` 10,000 11.8 s to 0.01 s.

What is left. The chat row still grows with n: each `offsetHeight` lays out the paragraph again, which is linear in the text (hypothesis: most of the 66.8 M at 2,000 tokens;
not profiled). `data += x` and `textContent += x`: the page builds the whole string, so
each call stays linear. Not changed.

## Tests

- `crates/html/src/dom/append_tests.rs` (6): the text, the UTF-16 length and the buffer size for one node and for nodes that take turns;
  random appends and `set_text` against `String`; a rebuild then more appends; the watcher reads the old text; comments.
- `crates/bare/src/browser_chardata_append_tests.rs` (14): random `appendData`, `insertData`, `deleteData`, `replaceData`, `splitText`, `normalize`
  and `data =` on 3 to 8 nodes in turns against a JS string model, with ASCII, Latin-1, two-byte text and surrogate pairs (8 seeds of 400 steps,
  3 seeds for comments), `innerHTML` and `textContent` after them, `cloneNode`, live ranges, the selection, `MutationObserver` records with and
  without `characterDataOldValue`, layout width after appends, errors, and the buffer size (linear for one node and four nodes).
  They passed on the old code, except the two buffer tests (45 MB and 11 MB for 30 KB of text) and the three expectations that were wrong in
  the test (fixed before the change).
- A pair split over two appends is not possible: the host refuses a lone surrogate (`NotSupportedError`), before and after. A test pins it.

## Changes of behavior

None that a page sees, with one exception. The text is read after the arguments are converted, and not before. A `valueOf` that edits the node
during the call now gives the standard result. Before, the edit used the old text.

## Not tested

`textContent +=` and `data +=` (unchanged). A text over 4 GB (the room is skipped when the buffer would pass `u32`). Miri: the two `unsafe` blocks
in `append.rs` write `NUL` room only, and were not run under Miri. Paint was not checked by pixels: the layout test reads widths.
