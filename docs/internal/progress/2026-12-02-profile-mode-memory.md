# open profile_mode=memory

## What changed
- `open` takes `profile_mode`: `disk` (default, as before) or `memory`.
- `memory` opens and locks no profile. It reads and saves no cookie or storage. The receipt says `profile memory (nothing saved)`.
- `state` works with `memory`: the page starts from the state and nothing is saved back.
- `memory` with `profile` is an argument error ("profile_mode memory takes no profile"). Another value is an argument error that names `disk` and `memory`.
- `bare-drive --profile-mode disk|memory` does the same for the CLI. With `--profile` it is a usage error.
- `ensure_session`, `run_steps` and `run_suite` do not accept `profile` today, so they got no option.
- offstage forwards the arguments and the schema of Bare unchanged (`internal/mcpserver/server_bare.go`), so it needs no change.

## Cost rows
No row of `cost_rows.txt` covers `crates/mcp` or `crates/drive`. The `bare` library is not changed. No row was run. No row is over the rule.

## Tests
- New `crates/mcp/tests/open_profile_mode_tests.rs` (4 tests): they failed before the change and pass now.
- `t`: pass. `cargo check -p bare-mcp -p bare-drive -p bare`: pass.
- End to end with the release `bare-mcp` over stdio: default open sets a cookie; memory open reads an empty `document.cookie`; the next default open reads the cookie again; `cookies.bin` is byte-identical.

## Not tested
`state` with `memory` (no test), Windows, `bare-drive --profile-mode` (compiled only), test262.
