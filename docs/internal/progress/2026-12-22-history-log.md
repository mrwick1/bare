# Profile step 3: the history log and its index

Design: [design-profile-daily.md](../design-profile-daily.md), part 2. Tracker: [daily-browser.md](../daily-browser.md), M3.

## Change

- `visit_log.rs`: an append-only log, `history.log` in the profile, with a CRC on each record. At start the log is read into one entry per URL (title, visit count, last visit). A torn tail, or a log with more than twice as many records as entries, is written again from the entries.
- `History::search` scans the entries: each word must be in the URL or the title, without case. The rank is the visit count divided by one plus the age in weeks.
- The shell records a visit when a tab shows a new document, and a new title when the title of the same document changes. Background tabs count too. Only `http` and `https` pages are kept. A window with no profile keeps its history in memory only.

The address bar does not show the history yet: step 4.

## Tests

`crates/bare/src/visit_log_tests.rs`: the search by URL and title, the rank, the kept schemes, a late title, the log across runs, a torn last record, the compaction (500 visits of one page shrink the log more than 10 times), and the visits of the shell with a title that a script changes. They did not build before the change. `t` passes.

## Cost

A visit appends one record of about 100 bytes, with no `fsync`. The index costs about 150 bytes per page plus the URL and the title twice (the lower-case copy for the search). Hypothesis: 10,000 pages take about 1.5 MiB. Not measured: the profile has no large history yet.

`cost_rows.txt` has no row of the shell or the history.

## Not tested

- A history of 10,000 pages: the search time and the RAM are estimates.
- A restored tab counts a visit when it loads.
