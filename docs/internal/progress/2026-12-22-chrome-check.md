# Chrome step 5: the mouse check of M2, and the loading bar ends at load

Design: [design-chrome.md](../design-chrome.md). Tracker: [daily-browser.md](../daily-browser.md), M2.

## Change

- The loading bar ends at the `load` event of the page, as in other browsers. Before, it stayed at two thirds while any fetch waited, and on github.com it did not end. The real-window check found this.

## Tests

`shell_chrome_tests::the_loading_bar_ends_at_the_load_event`: a page starts a slow fetch in its `load` handler; the bar must show `Done`. It failed before the change (`Rest`). `t` passes.

## Real window (the M2 check)

offstage screen 1280x800 at scale 1, `bare --window https://example.com`, release build of main after #1336. Each action was a mouse click on the band or the page. The keyboard typed only the text of a URL or a search.

| # | Action | Result |
| --- | --- | --- |
| 1 | Start on example.com | The page and the band show |
| 2 | Click the field, type `wikipedia.org`, Enter | wikipedia.org opens |
| 3 | Click the link "English" | en.wikipedia.org Main Page opens; the tab name changes |
| 4 | Click back | wikipedia.org shows again |
| 5 | Click `+`, type `news.ycombinator.com`, Enter | Hacker News opens in a second tab |
| 6 | Click the field, type `github.com`, Enter | github.com opens in that tab |
| 7 | Click the first tab, click the field, type `rust lang`, Enter | A DuckDuckGo search opens |
| 8 | Click the result "Rust Programming Language" | rust-lang.org opens |
| 9 | Click the cross of the second tab | The tab closes; one tab is left |

Five sites (example.com, wikipedia.org, news.ycombinator.com, github.com, rust-lang.org) and a search opened with the mouse. The check passes.

Bare bugs found and filed with `report_issue`: the Hacker News titles are centered (a quirks-mode table does not reset `text-align`), and the github.com hero is empty.

## Idle RSS

Nested Hyprland, scale 1, example.com, VmRSS 8 s after the start, 3 runs each.

| Window | Runs (kB) | Median |
| --- | --- | ---: |
| With the band | 20,324, 20,236, 20,432 | 20,324 |
| `--no-chrome` | 20,432, 20,000, 20,428 | 20,428 |

The band does not raise idle RSS: the two medians are within the spread.

## Cost rows

`cost_rows.txt` has no row of the shell.

## Not tested

- Back and forward when there is no history: the buttons are not drawn grey yet.
- The cursor does not change to a hand over the band.
