# Chrome step 3: the mouse on the band

Design: [design-chrome.md](../design-chrome.md). Tracker: [daily-browser.md](../daily-browser.md), M2.

## Change

- `Places::hit` gives the part of the band under the pointer: a tab, the cross of a tab, `+`, back, forward, reload or the address field.
- A left press on a tab shows it. A press on its cross, or a middle press on the tab, closes it. The last tab closes the window, as `x` does.
- `+` opens `about:blank` in a new tab.
- Back, forward and reload do what `H`, `L` and `r` do.
- A press on the address field opens the command line with `open <URL>`, as `O` does. Step 4 edits the text in the field itself.

## Tests

`crates/bare/src/shell_chrome_tests.rs`: a click on a tab and on its cross, a middle click, `+`, and back, forward and reload. The 4 tests failed before the change. `t` passes.

## Cost rows

`cost_rows.txt` has no row of the shell.

## Not tested

- In a real window: the mouse check of M2 is step 5.
- The cursor does not change to a hand over the buttons.
