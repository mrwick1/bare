# Network control, PR 1: read response and request bodies

Design: `docs/internal/design-network-control.md` (owner approved 2026-12-02, recommendations taken).

## What changed

- `bare-net`: `capture.rs` (a ring of 8 MiB, at most 1 MiB for each body by default), `trace::Rec::id`, a wrapper `Source::Capture` in `Client::start`. A fork shares the capture.
- `bare-drive`: each `network` line ends with ` #N`. `diag::body` formats a captured body. `Session::with_client` gives each session its own capture, off.
- `bare-mcp`: `network` takes `capture=on|off`, `max_bytes`, `url_contains`, `body=N`, `part`, `offset`.

## Checks of the design

- "Tests that compare whole lines": none found. The only reader of the lines is the `network` tool.
- Where the capture sits: after `Decoded`, so the bytes are what the page sees (a gzip reply is kept decoded).
- A request with no timing record (tracing off) gets a number from `trace::alloc_id`, so a library user can use capture without tracing.

## Cost rows (no capture set)

Rows: `fetch_load`, `xhr_load`, `resources_load`, `loader_load` (24 rows of `cost_rows.txt`).
Base: f0a0ba67 (merge-base). New: this branch. Machine: archMachine, 16 cores, under load from other builds.
`tools/js/cost_matrix.sh -a -g 'examples/(fetch_load|xhr_load|resources_load|loader_load)'`, 3 runs each, minimum.

- Mean change under glibc: +0.027%.
- Largest: `fetch_load bytes 10` +0.364%, `resources_load large 10` +0.172%, `resources_load small 1` +0.100%. All other rows are within +0.09%.
- No row is over +0.5% under glibc, so the jemalloc runs did not run (the rule needs both allocators).

## Tests

- `net` `capture_tests`: 6 tests (JSON reply and POST body read back, cut at `max_bytes`, page drops the body early, capture off holds 0 bytes and a URL filter skips, ring drops the oldest at 8 MiB, a client with no capture).
- `drive` `diag_body_tests`: 5 tests (line ends with `#N`, JSON text, cut and offset, binary size and hash, partial capture and missing body).

## Not tested

- Windows.
- HTTP/2 and https replies through capture (the wrapper is above both; no test sends one).
- Service worker and iframe requests (same client fork; not tested here).
- Instruction cost with capture on.
