# Profile step 4: suggestions in the address bar

Design: [design-profile-daily.md](../design-profile-daily.md), part 2. Tracker: [daily-browser.md](../daily-browser.md), M3.

## Change

- The shell searches the history (`History::search`, at most 8 pages) when the text of the address bar changes. The URL that Ctrl+L shows lists nothing until the first key.
- The rows show under the address field, over the top of the page: the title, then the URL in blue.
- ArrowDown and ArrowUp in the address bar move the pick (`Act::Suggest`). The pick goes round through the typed text. Enter opens the picked page. Typing clears the pick.
- A click on a row opens the page. A click on the page under the rows goes to the page.
- The `:` line keeps its own history walk on ArrowUp and ArrowDown.

## Tests

`crates/bare/src/shell_suggest_tests.rs`: the keys, the list for typed text, Down then Enter, and a click on a row. They did not build before the change. `t` passes.

## Check

Real window (nested Hyprland, scale 1, release build): pages a, b, c and b again were opened through the address bar. Ctrl+L, then `page`, listed 3 rows: Page b first (2 visits), then Page c and Page a. Down twice picked Page c. Enter opened Page c.

## Cost

The search runs once per changed bar text, not per frame. The rows draw only while the bar is open. `cost_rows.txt` has no row of the shell or the history.

## Not tested

- The search time on a history of 10,000 pages.
- Bookmarks do not rank first yet: step 5.
