# Emulation, PR c: geolocation and its permission (2026-12-02)

Design: `design-emulation.md` section 8. Builds on `2026-12-02-emulation-b.md`.

## What changed

- `navigator.geolocation`, `Geolocation`, `GeolocationPosition`, `GeolocationCoordinates` and `GeolocationPositionError` (`shims/geolocation.js`, `browser_geolocation.rs`). The shim runs at the first read of the getter or of one of the four names. A page that never reads them pays nothing.
- `getCurrentPosition`, `watchPosition` and `clearWatch`. A result comes in a timer task of 0 ms. `timeout` and `maximumAge` are not read.
- Order of the checks: secure context and permission (code 1), then the position (code 2). A page that is not a secure context gets code 1 with the Chrome text. A loopback page is a secure context.
- Permission: `Emulation::geolocation_permission` first (any origin, not saved in a profile), then the decision of the origin in the session store. With a position and no permission field, the emulation grants. `permissions.query({name: "geolocation"})` uses the same lookup: `granted`, `denied`, or `prompt` with no decision (as before this PR).
- A live change of the position or the permission calls each watcher again and fires `change` at the `PermissionStatus` objects whose state moved. `fire_permission_changes` is now shared with `Browser::set_permission`.
- MCP: `open` and `emulate` take `geolocation` (`{latitude, longitude, accuracy?}`, accuracy 0 by default, `null` clears) and `geolocation_permission` (`granted` or `denied`). A bad value is an error that names the field. The state in the reply lists both.

## Design items checked

- "No decision gives code 1, as for notifications. To verify against Chrome headless": not checked. No Chrome ran. The doc keeps it as "to verify".
- The existing test `other_names_say_prompt...` expects `geolocation` to say `prompt`. The first version of this PR said `denied` and broke it. The lookup now keeps `prompt` with no decision.

## Tests

- `bare/src/emulation_geolocation_tests.rs` (9) and `mcp/tests/emulation_geolocation_tests.rs` (3, through `bare-mcp` against a local page; `eval` waits for the promise). All pass. The notification permission tests (7), and the a1, a2 and b tests that I re-ran, pass.

## Cost rows

Machine: archMachine. Base: `3dbc563a` (origin/main). New: `feat/emulation-c`. Release builds of `-p bare --examples`. 16 rows (`web_apis_load`, `platform_load`), glibc. No emulation option set. No row is over +0.5%, so jemalloc did not run. Mean +0.004%. Highest: `web_apis_load segmenter 10` +0.136%. Lowest: `web_apis_load abort 1` -0.081%.

## Source size

Source: 258 added lines, of which 100 are the shim. Tests: 298 added lines.

## Not tested

Chrome: the error texts, the timing and the permission result with no decision were not compared. A worker has no `navigator.geolocation`. `timeout` and `maximumAge`. A real window. Windows. A `PermissionStatus` that the page made before a change of the decision in the store through a tool (no tool sets it).
