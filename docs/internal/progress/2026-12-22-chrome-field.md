# Chrome step 4: the address bar and the keys of other browsers

Design: [design-chrome.md](../design-chrome.md). Tracker: [daily-browser.md](../daily-browser.md), M2.

## Change

- A click on the address field, or Ctrl+L, starts the address bar: the line editor of the command line, drawn in the field, with the URL selected. The first typed character or delete replaces the URL. A caret move keeps it. Enter opens the text through `url_of` (a URL, or a search). Escape, or a click on the page, ends the bar.
- Ctrl+T and `+` open `about:blank` in a new tab and start the bar with no text.
- In NORMAL and INSERT: Ctrl+W closes the page, Ctrl+Tab and Ctrl+PageDown show the next page, Ctrl+PageUp the previous one, Ctrl+R and F5 reload. Before, these keys went to the page. The vim keys have no Ctrl, so none of them changed.

## Tests

`crates/bare/src/shell_address_tests.rs`: 5 tests of `Keys` (the first key replaces the URL, a caret move keeps it, Backspace and Escape, the `:` line is not the bar, the browser keys in NORMAL and INSERT) and 2 of `Shell` (a click on the field then typing opens the URL; Ctrl+T opens a tab with the bar). They did not build before the change. `t` passes.

## Cost rows

`cost_rows.txt` has no row of the shell.

## Not tested

- In a real window: step 5.
- Ctrl+Shift+Tab: `Key` has no Shift, so it acts as Ctrl+Tab (next page).
- A page that uses Ctrl+W, Ctrl+T or Ctrl+R for itself does not get them.
