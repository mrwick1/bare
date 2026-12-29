# A find by a phrase reads the page once

An agent finds a control by a phrase: `find query="open order 7"`, or `act query=...`. The find scores each control of the page. For each control it looked for the box around it (a row, a form,
a landmark) and made the text of that box, to keep 60 characters of it. In a page with a `<main>` and no nearer box, that is the text of the whole page, once for each control. 2 times the
controls cost 4 times the work.

The score also cut each text into words, looked each word up piece by piece in a list of 30,000, and read a row of 256 numbers for each piece. The controls of a page share most of their words.

Now a find makes the text of each box once and keeps it for the other controls. It cuts each word once, reads each row once, and compares a context that some controls share with the phrase once.
It keeps one number for each text, not its 256 numbers. The Unicode tables serve only the characters that are not ASCII. The answer does not change: the sums run in the same order.

Other designs: stop the text of a box after 60 characters (each control still starts again, and a hidden part first costs the same), keep the texts from one find to the next (it needs memory
and a rule for each change of the page), or score fewer controls (it can lose the right one).

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base f1df2efe5. Instructions and time of one `find query` call of `bare-mcp` (3 runs of 3 calls; the spread is below 1% on the
local pages and the Python page).

| Page | before | after |
|---|---|---|
| Python docs, `os` module (1,399 controls) | 18,483 M, 1,776 ms | 227 M, 32 ms |
| 2,000 cards in `<main>` | 20,391 M, 1,195 ms | 141 M, 17 ms |
| 200 cards in `<main>` | 239 M, 16 ms | 14.7 M, 3 ms |
| 2,000 table rows, 3 controls each | 1,247 M, 120 ms | 409 M, 40 ms |
| 2,000 list items | 611 M, 61 ms | 241 M, 25 ms |
| Wikipedia article (1,064 controls) | 1,186 to 1,399 M | 172 to 314 M |
| github.com repository | 125 to 252 M | 121 to 159 M |

10,000 cards take 696 M and 91 ms now. We did not run them on the base: the cost there grows with the square.

Peak memory after an `open` and 3 finds (3 runs): 2,000 table rows 89 MB before, 59 MB after. 2,000 cards 71 MB before, 54 MB after.

The cost rows run no find, and only `crates/drive` changed. So we did not run them.

The full matrix on main (a1140a515 to f1df2efe5, 402 rows) has two rows over the rule: `sheets_load dynamic 10` (+0.51% and +0.56%) and `form_load validity 10` (+0.75% and +0.86%).

## Checks

- `snap_find_query_tests.rs`: 10 times the controls read at most 12 times the elements, on 4 kinds of page. Without the kept boxes this test fails. A second test checks that each control
  keeps its own box and context.
- The score of each candidate is the same number to the last bit on both builds, for 16 phrases on 8 pages (English, Japanese and Arabic among them). Only a control with another place on the page between two loads has another score.
- `findrank_parity_tests.rs` (the features equal those of the Python lab) and the token tests.
- All tests of `bare-drive` and `bare-mcp`.
