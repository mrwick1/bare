# Profile step 6: the D-Bus client and the portal call

Design: [design-profile-daily.md](../design-profile-daily.md), part 4. Tracker: [daily-browser.md](../daily-browser.md), M3.

## Change

- `bare-os/src/portal.rs` (Linux only): `open_files(&Pick)` calls `org.freedesktop.portal.FileChooser.OpenFile` on the session bus and gives the chosen paths. A cancel gives no paths.
- The D-Bus client is in the same file, with no new dependency: the address (`unix:path=` or `unix:abstract=`), `AUTH EXTERNAL`, `Hello`, `AddMatch` for the `Response` signal of the request, the call, and the signal. It writes and reads little-endian messages, and skips values of any type that it does not use.
- `Pick` maps to the portal options: `handle_token`, `multiple` and `filters` (globs and MIME types).
- `file://` URIs become paths, with `%XX` decoded. Other URIs are dropped.

Nothing calls `open_files` yet: step 7 connects it to a click on a file input.

## Tests

`crates/os/src/portal_tests.rs`:

- A fake bus on a Unix socket: the chosen files (with a signal of another request first, and a `current_filter` value to skip), a cancel, and an error reply.
- A real `dbus-daemon` with a private configuration and no service: the login, `Hello` and `AddMatch` work, and the call names `ServiceUnknown`.
- A bad address.

The tests were written together with the code in this step, not before it.

A first version of the real-daemon test used `dbus-daemon --session`. That daemon started the real portal of the desktop, which opened a GTK file dialog. So the client works with `xdg-desktop-portal` 1.x. The test now uses a configuration with no service directory.

## Cost

No change to the page, the engine or the network. `cost_rows.txt` has no row of `bare-os` portal code.

## Not tested

- KDE and GNOME portals. Only the GTK portal on Hyprland answered.
- A big-endian bus message: the client refuses it.
