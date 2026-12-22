# Fix: the first page of a window ignored the saved HSTS hosts

Tracker: [daily-browser.md](../daily-browser.md), M4.

## Bug

The real-window check of M4 opened `https://hsts.badssl.com/` (the reply sets HSTS), closed the window, and opened `http://hsts.badssl.com/` in a new window. The page stayed on `http://` and showed the red "not working" image. `hsts.bin` held the host.

Cause: `main` opened the first page before the shell read `hsts.bin`. Pages opened later were upgraded.

## Fix

`Profile::prime(&Client)` gives the client the HSTS hosts of the profile. `main` calls it before the first page opens.

## Tests

`crates/bare/src/profile_hsts_first_tests.rs`: a primed client answers `http://www.first.test/` with the 307 upgrade. The test did not build before the change. `t` passes.

## Real check (nested Hyprland, release build, 2026-12-22)

The same two windows: the second one opened `https://hsts.badssl.com/` and showed "HSTS is working." Before the fix it showed the red `http://` page.

## Cost

One read of `hsts.bin` more at window start (it holds a few hosts). No cost row covers it.
