# The changes of a page are compared in one pass

After each action, `bare-mcp` tells the agent what changed on the page. It lists the changed lines and the new texts. A text that a changed line shows in quotes is not listed again. To know that,
it looked for each new text in each changed line, and made the quoted form of the text again for each line. When a click draws a list again (a filter, a sort, the next page), all lines
and all texts are new: 2 times the rows cost 4 times the work.

Two more loops had the same form: for each changed row, the search for the rows that hold it went back to the start of the list.

Now one pass collects the strings in quotes of the changed lines in a set, and each text asks the set once. One pass with a stack gives the rows that hold a changed row. The reply does not
change.

Other designs: compare with the names of the rows only (it misses the values and the contexts that a line shows), or stop after the first texts that the reply has room for (the reply also counts
the others).

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base f1df2efe5. Instructions and time of one `act op=click` of `bare-mcp`. The click draws all rows of the list again, with a link,
a text and a button in each. 3 runs of 3 clicks, spread below 0.1% (instructions).

| Page | before | after | the click with no snapshot |
|---|---|---|---|
| 2,000 rows, all drawn again | 20,854 M, 787 ms | 311 M, 26 ms | 215 M, 20 ms |
| 200 rows, all drawn again | 232 M, 11 ms | 42 M, 4 ms | 31 M, 3 ms |
| 2,000 rows, one text changes | 73.6 M, 7 ms | 73.7 M, 7 ms | |

The cost rows run no snapshot, and only `crates/drive` changed. So we did not run them.

## Checks

- `snap_diff_tests.rs`: the old forms are in the test. The rows are the same on 3,000 random lists, and the texts are the same on 20,000 random groups of lines with quotes, backslashes and
  control characters. A list of 300,000 changed rows ends.
- All tests of `bare-drive` and `bare-mcp`.
