# Short receipts for `close` and `step` (2026-12-02)

Offstage item 2. Agents pay the tokens of every call. `close` gave the full JSON report, with the whole cookie jar of the profile (58 cookies of unrelated sites in one measured case). `step` gave the JSON report with tick telemetry for each step.

## What changed

- `close` gives one line: `closed NAME (N cookies set this session, profile default)`. N counts the cookies that are not in the profile (or the saved state) at `open`. A session without a profile says `in memory`. A failed step of the session adds `; FAILED KIND`. `report: true` gives the full JSON report as before, with the whole jar (not cut to this session: the report is the old output, so a change would be a second change).
- `step` is compact by default (`ok (12 ms)` or `FAILED ...`). `report: true` or `compact: false` gives the JSON report with `ticks`. `open`, `act` and `ensure_session` do not change. `run_steps` and `run_suite` do not change.
- Tests in `server.rs`, `agent_guidance.rs` and `notifications_*` read the JSON of `step` or `close`. They pass `report: true` now.
- Offstage passes the arguments of `browser_*` calls through and copies the tool list of Bare, so `report` needs no change there (`internal/mcpserver/server_bare.go:35`, `:141`).

## Numbers

Release `bare-mcp` over stdio on a local page that sets 3 cookies. An earlier process left 15 cookies of other names in the default profile. Same binary: `report: true` is the old output. Two `step` lines and one `close`.

| Call | Before (chars) | After (chars) |
|---|---|---|
| `close` | 3278 | 57 |
| `step` (2 lines) | 3703 (it also holds the records of the `open`) | 9 |

Machine: archMachine, 1 run (the sizes do not vary).

## Tests

`crates/mcp/tests/close_receipt_tests.rs` (3): the receipt is at most 128 characters, says 3 cookies, and holds no cookie of the earlier process. `report: true` lists all cookies. `step` is compact, and `report: true` has `ticks`. Also run: `server`, `agent_guidance`, `notifications_*`, `popup_callback_tests`, `ensure_session_*`, `recovery`, `observations`, `responsiveness`, `integration`.

## Cost rows

None. `cost_rows.txt` has no row for `crates/mcp`, and no engine code changed.

## Not tested

- A failed profile save. The saver prints it to stderr only (`bare/src/profile.rs`, `Saver::write`). Neither the old report nor the receipt shows it. The receipt does not say `saved` for this reason.
- Windows. The change is platform independent; the new test sets `BARE_DATA_DIR` only.
- The other `bare-mcp` test files, which `t` runs. `observations::an_action_without_snapshot_does_not_wait_for_a_busy_page` hangs on this loaded machine. It uses `act`, not the changed code.
