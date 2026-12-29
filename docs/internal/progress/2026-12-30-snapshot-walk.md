# The outline of a page asks for the focus once

After each action, `bare-mcp` makes an outline of the page and compares it with the last one. For each line it asked the page which element has the focus. The answer walks from that element up to
the root and reads some attributes on the way. It is the same for all lines.

Now the outline asks once. It also copies no names to compare a text with its neighbours, makes no list for the children of each element, and rejects a role name by its first letter.

A bigger change is possible: keep the lines of the parts of the page that did not change. A line depends on more than its own element (labels, the focus, the values of fields, the place in the
window), so each of these needs a mark. We did not do it: the outline of 2,000 rows takes 5 to 9 ms.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base f1df2efe5 with the change of `2026-12-30-diff-lines.md`. Instructions of one call of `bare-mcp` (3 runs of 4 calls, spread below 3%).

| Page | call | before | after |
|---|---|---|---|
| 2,000 table rows | click | 132.6 M | 112.3 M |
| 2,000 table rows | press | 128.4 M | 106.0 M |
| 2,000 table rows | snapshot | 117.6 M | 109.2 M |
| 2,000 cards | click | 73.5 M | 57.9 M |
| 2,000 cards | press | 70.0 M | 54.0 M |
| 2,000 cards | snapshot | 62.4 M | 54.8 M |
| Python docs, `os` module | press | 89.7 M | 77.1 M |

The cost rows run no outline, and only `crates/drive` changed. So we did not run them.

## Checks

- All tests of `bare-drive` and `bare-mcp`. The outline tests compare whole replies.
- The replies of 9 calls (snapshots of both modes, key, scroll, click, `read`, `links`) are the same on both builds on 8 pages: 3 local pages, Wikipedia in English and Arabic, the Python and
  Rust docs and github.com. A ninth page (MDN) differs from load to load on one build too.
