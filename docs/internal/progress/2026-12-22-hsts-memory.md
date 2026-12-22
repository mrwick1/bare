# Safety step 2a: HSTS in memory

Design: [design-safety.md](../design-safety.md), part 1. Tracker: [daily-browser.md](../daily-browser.md), M4.

## Change

- `bare-net/src/hsts.rs`: the hosts that sent `Strict-Transport-Security` over HTTPS, with the end of the mark and `includeSubDomains`. `max-age=0` removes a host. IP hosts, and headers with a bad or repeated directive, are ignored.
- `Client::attempt` gives an `http://` URL of a marked host a `307` to `https://` with no request, as Chrome does. Port 80 becomes the default port; another port stays. All fetches go through `attempt`, so navigation, subresources and redirects get the upgrade. A fork of the client shares the hosts.
- `Client::note_hsts` marks a host by hand (tests, and the preload table later).

The marks live in memory only. The profile file comes in the next PR.

## Tests

`crates/net/src/hsts_tests.rs`: the expiry, subdomains, `max-age=0`, bad headers and IP hosts, and the `307` from the client and from a fork. They did not build before the change. `t` passes.

## Cost

One mutex lock and an empty-map test per network try. `cost_rows.txt` has no network row.

## Not tested

- A `ws://` URL of a marked host is not upgraded: WebSocket opens its own connection.
- A cached `http://` reply is served without the upgrade: the cache lookup runs before `attempt`.
