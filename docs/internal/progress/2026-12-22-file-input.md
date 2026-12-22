# Profile steps 7 and 8: file inputs open the portal, and the M3 check

Design: [design-profile-daily.md](../design-profile-daily.md), part 4. Tracker: [daily-browser.md](../daily-browser.md), M3.

## Change

- The activation of `<input type=file>` (a click in the window, or `click()` from a script) records a `FileAsk` in `agent.rs`: the input, `multiple` and `accept`. Only a window or a driver with a policy reads it. A disabled input asks nothing.
- The shell calls `bare_os::portal::open_files` on a thread, because the dialog can stay open for minutes. One dialog at a time. The thread wakes the window when the answer comes.
- The answer goes through `Page::upload`, the same path as the driver's upload: the size limit, `multiple`, then `input` and `change`. The answer is dropped when the tab shows another document. A cancel changes nothing.
- `accept` becomes one portal filter: MIME types as they are, and `.ext` as `*.ext`.
- Systems other than Linux get a `Pick` type and an `open_files` that gives an error.

## Tests

`crates/bare/src/shell_file_input_tests.rs`, with a fake picker: a click on the input gives it two files and the filter of its `accept`, a button that calls `click()` on a hidden input, and a cancel. They did not build before the change. `t` passes.

## Check

Offstage screen with a private session bus (no service directory), `xdg-desktop-portal` and `xdg-desktop-portal-gtk` started on it, and the release build. A click on the file input opened the GTK "Open file" dialog in the screen. The path of a 22-byte file was entered, and the page showed `chosen: pickme.txt 22 bytes`.

Bug found and filed: a file input draws as an empty box, with no button and no file name.

## Cost

A click on a file input costs one thread while the dialog is open. `cost_rows.txt` has no row of the shell. The change in `activate` is one tag test per activation.

## Not tested

- KDE and GNOME portals.
- A Flatpak or Snap sandbox: the document portal was not running, so the portal gave host paths.
