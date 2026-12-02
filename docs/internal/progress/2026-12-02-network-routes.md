# Network control, PR 2: mock requests with `route`

Design: `docs/internal/design-network-control.md` (owner approved 2026-12-02, recommendations taken). PR 1 (bodies): `2026-12-02-network-capture.md`.

## What changed

- PR 2a (#1225, merged): `bare-net` `routes.rs` (rules, glob, `answer`, `Parts`), `Client::routes`, a check in `Client::start`, a cache bypass in `load` and `hop_stream`, `trace::Rec::mock`.
- This PR (2b): `bare-drive` steps `route` and `unroute`; `Session::with_client` gives each session its own `Routes`; a `network` line shows ` mock #N` after the size.
- `bare-mcp`: the tool `route` (`op` add, list, remove, clear).

## Checks of the design ("to verify" items)

- Step quoting: the URL is the first word or a quoted text (it can hold `=`). The rest are `key=value` pairs. The action word is needed.
- Virtual clock: it has no per-request delay, so `delay` sleeps real time in every mode.
- `body_file`: same rule as `Page::upload` (a regular file), with a limit of 16 MiB. It is checked at `add` and read when the route answers.
- CORS: `Client::start` reads the `Origin` header and the credentials mode (`plan.cookies.on`), as the embedder check does. A JSON POST to another origin works with one rule (the preflight is answered).
- Downloads: `fork_alone` keeps the rules (test in `routes_tests.rs`).

## Decisions where the design left room

- A request that any rule matches does not use or fill the reply cache, also for `delay` (it then goes to the network).
- A preflight answered for the agent is not a hit and does not use up `times`.
- A `body_file` that cannot be read when the route answers gives a 500 with the reason in the body.
- `list` shows `hits=N` and `times_left=N`.

## Cost rows (no rule set)

Rows: `fetch_load`, `xhr_load`, `resources_load`, `loader_load` (24 rows of `cost_rows.txt`).
Base: edf073cf (main with PR 1). New: this branch. Machine: archMachine, 16 cores, under load from other builds.
`tools/js/cost_matrix.sh -a -g 'examples/(fetch_load|xhr_load|resources_load|loader_load)'`, 3 runs each, minimum.

- Mean change under glibc: -0.015%.
- Largest: `resources_load small 1` +0.363%, `resources_load large 1` +0.264%. Eight rows are lower by more than 0.1%. The spread between rows is noise of the examples, not of this change (hypothesis).
- No row is over +0.5% under glibc, so the jemalloc runs did not run (the rule needs both allocators).

## Tests

- `net` `routes_tests`: 12 tests (mocked 500 with no server, abort kinds, delay, `times`, last rule wins and method, glob forms, cache bypass and no store, CORS and preflight, preflight is not a hit, `body_file`, no rule, forks).
- `bare` `browser_routes_tests`: 5 tests (fetch 500, aborted fetch and XHR, XHR and script, iframe, cross-origin JSON POST).
- `drive` `steps_route_tests`: 4 tests.

## Not tested

- Windows.
- A service worker or a worker that calls `fetch` (same client fork; not tested here).
- `delay` with 3 or more requests at once (the slot wait).
- Instruction cost with a rule set.
