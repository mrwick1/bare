# Profile step 2: tab restore with lazy tabs

Design: [design-profile-daily.md](../design-profile-daily.md), part 1. Tracker: [daily-browser.md](../daily-browser.md), M3.

## Change

- `session.bin` in the profile holds the current tab, and the URL and the name of each tab (`Profile::save_tabs`, `Profile::load_tabs`). It uses the same write rule as the other profile files: a temporary file, `fsync`, a rename, and a CRC.
- The shell writes the tabs when they change, at most once per second, and at drop. The change key hashes the current index and the document key of each tab, so no URL is built on a tick with no change.
- A slot holds `Option<Page>`. A restored tab has no page until it becomes the current tab (`Shell::restore`, `wake_tab`). The current slot always has its page. A URL that does not open gives `about:blank` and a message.
- `bare --window` with no URL restores the tabs of the last window, with the last current tab loaded. With a URL, the URL opens after the restored tabs as the current tab. With no session, the window opens `about:blank` with the address bar ready.

## Tests

`crates/bare/src/shell_session_tests.rs`: the round trip of the session file, a damaged file, restored tabs that load only when shown, a close that loads the restored tab that takes the place, and the writes on change and at drop. They did not build before the change. `t` passes.

## Real window (the M3 check, tab restore)

offstage screen 1280x800, release build, a local HTTP server with pages `a`, `b` and `c`.

1. `bare --window http://127.0.0.1:8791/a.html`, then `+` and the URL of `b`, then `+` and the URL of `c`, then a click on tab `b`.
2. `kill -9` of the process.
3. `bare --window` with no URL.

The window title was `[2/3] Page b — bare`. The screenshot of the band and the top of the page was byte-identical to the one before the kill: tabs `Page a`, `Page b` (current), `Page c`. A click on tab `a` loaded it. The check passes.

## Cost rows

`cost_rows.txt` has no row of the shell or the profile.

## Not tested

- A crash inside the one second between a change and its write: that change is lost.
- Form data and scroll positions are not restored (out of scope).
