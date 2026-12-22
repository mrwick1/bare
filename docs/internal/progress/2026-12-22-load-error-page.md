# Fix: a failed load in the window showed a blank page

Tracker: [daily-browser.md](../daily-browser.md), M4.

## Bug

`bare --window https://revoked.badssl.com/` showed a blank white page and a loading bar stuck at one third. Standard error had only "bare: page: network error: tls". The user could not see that the certificate was revoked.

## Fix

- A live session (the window) shows an error document at the failed URL: "This page did not load", the reason, and the URL. The document has no script. A session that is not live still stops with `LoadFailed`, as before.
- `load_error_text` names a rejected certificate: "the certificate is revoked", or "the certificate is not valid". Other causes keep only their kind (`dns`, `connect`...), because the rest of the text can name a host.

## Tests

`crates/bare/src/browser_session_load_error_tests.rs`: a live load of a refused port shows the error page with the URL; the certificate texts. The tests did not build before the change. `t` passes.

## Real check (nested Hyprland, release build, 2026-12-22)

`https://revoked.badssl.com/` shows "This page did not load / network error: the certificate is revoked / https://revoked.badssl.com/".

## Cost

Only a failed load does more work: one small document. No cost row covers it.

## Not tested

- The back button after an error page.
- An error page in a frame (frames keep their old path).
