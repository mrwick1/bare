# Host, socket and thin client (step 5)

## What changed
- `bare_os::ipc`: `own_folder`, `absolute`, `has_own_folder`, `peer_uid`, `euid`, `detach`, `owner_and_mode`.
- `bare-mcp --host` (`host_server.rs`): socket in `$XDG_RUNTIME_DIR/bare`, folder mode 0700, peer uid check, lock file for the start race, one mutex for the end race.
- Thin client (`thin.rs`, `BARE_MCP_HOST=1`, Linux): starts the host with `systemd-run --user --working-directory=/` (fallback: `setsid`, folder `/`). It pipes stdin and stdout. When the host ends, each open `tools/call` gets an error.
- `hostmode.rs`: socket paths (FNV-1a of the data folder), eligibility (section 8.4), hello line.
- The host runs with the folder `/`. `BARE_MCP_HOST_START` (`systemd` or `session`) tells it how it started. Step 6 shows it in `--host-status`.
- `open` receipt says `host: not used: <why>` when the host cannot be used (text form tested; the JSON form is not tested).
- The host refuses a client whose `TZ` differs from its own: the client then runs in its own process.
- `window: true` is refused when the `WAYLAND_DISPLAY` of the client is not the one of the host.
- Test hook `BARE_MCP_HOST_SYSTEMD_XDG`: a test with a private runtime folder names the real one for `systemd-run`.

## Paths that another thread uses
`unshare(CLONE_FS)` alone is not enough. A pool thread keeps the folder of the thread that started it. Found by test: the download of agent B went to the folder of agent A.
Fix: a path that outlives the call becomes absolute in a thread that has its own folder (`bare_os::ipc::absolute`). A stdio server has no own folder, so its texts do not change. A pool thread started in a host leaves the folder and starts in `/` (`parallel.rs`, 7 lines): a missed path fails and never lands in another agent's folder.

| Path | Read or written on | Treatment | Test |
| --- | --- | --- | --- |
| `downloads_dir` (`open`, `Downloads::new`) | pool thread (the download) | absolute at `Downloads::new` | `a_downloads_folder_...` |
| `route` `body_file`, step `route ... file` | pool thread (a request matches) | absolute in `Parts::spec` | `a_route_body_file_...` |
| `upload` files (tool and step) | checked on the session thread; read when the page reads the file, on the page thread | absolute in `control.rs` | `an_upload_with_a_relative_path_...` |
| `secrets_file` | session thread, at once | none | `a_secrets_file_...` |
| state `file` (`open`, `save_state`, `ensure_session`, step `save-state`) | session thread, at once | none | `a_state_file_...` |
| `screenshot` `path`, step `shot` | session thread, at once | none | `a_screenshot_path_...` |
| `run_suite` `dir` | one-shot thread; its child `bare-drive` starts in the folder of that thread | none | `a_suite_folder_...` |
| temp, capture and `out` folders | absolute (`Shared::tmp`) | none | `two_agents_with_one_session_name_...` |

Not found: a tool `save_test` in `bare-mcp`. Other path arguments of the tools were read in `main.rs`; each is in the table.
Thread names were not checked for other pool users (the web worker threads start from a page thread and share its folder).

## Environment of the host
The host gets only what the unit passes. Variables without the `BARE_` prefix that the crates read:

| Variable | Read by | Decision |
| --- | --- | --- |
| `XDG_RUNTIME_DIR` | socket, portal, Wayland | passed |
| `WAYLAND_DISPLAY` | window | passed; another display at `window: true` is refused |
| `DBUS_SESSION_BUS_ADDRESS` | file dialog (`portal.rs`) | passed when set |
| `HOME` | cache, data and config folders | not needed: the user manager sets it |
| `XDG_CACHE_HOME`, `XDG_DATA_HOME`, `XDG_CONFIG_HOME` | folders | passed when set (`BARE_DATA_DIR` is always passed) |
| `TZ` | JS dates (`bi_date.rs`) | passed; a client with another value gets an own process |
| `TMPDIR` | temp folders | passed when set |
| `MALLOC_ARENA_MAX` | `parallel.rs` | not needed: the host sets its own |
| `SystemRoot` | Windows only | not needed |
| `PATH`, `LANG`, `LC_*`, `DISPLAY`, `HTTP(S)_PROXY`, `NO_PROXY`, `SSL_CERT_*` | no crate reads them | not needed |
The proxy is `BARE_PROXY`: a `BARE_*` variable outside the short list gives an own process (section 8.4).

## Tests (real processes, private data and runtime folders)
- `host_profiles_tests` (design tests 1, 2), `host_start_end_tests` (test 6), `host_scope_tests` (test 5), `host_folders_tests` (test 7, 8 tests), `host_fallback_tests` (5 tests): all pass. Each file ran 20 times in a row: 20/20.
- `bare-net` `parallel_folder_tests`: 2 passed. I did not run the first one against the code without the guard.
- Not tested: the peer check with a second user (one user cannot make that peer); the JSON form of the `host: not used:` note.

## Every file of `crates/mcp/tests`, twice
- Without the variable: 62 files and the bin: 63 results, 349 passed, 0 failed.
- With `BARE_MCP_HOST=1`, private `BARE_DATA_DIR` and `XDG_RUNTIME_DIR` for each file: 63 results, 341 passed, 8 failed. These do not run through the host:

| Test | Reason |
| --- | --- |
| `open_profile_lock_tests::a_second_session_joins_the_profile_and_another_process_is_refused_with_the_next_step` | It expects a second process to be refused. Both are one host now: the profile is shared. |
| `shared_profile_tests::a_second_process_on_a_held_profile_is_refused` | Same. |
| `scratch_cleanup_tests::no_bare_mcp_folder_stays_after_the_end_of_input` | It looks for `bare-mcp-<pid of the client>-`. The host has its own pid, and the host folder of a client is `<host pid>-<n>-`. |
| `act_query_tests::a_candidate_ref_from_the_failure_can_be_used_in_the_next_call` | It reuses a ref id from one process in the next process. The ref counter (`NEXT_REF`) is host-wide. |
| `snapshot_since_tests::a_navigating_act_returns_a_short_card` | The card is over 600 characters: ids (`NEXT_DOC`, `NEXT_REF`) are host-wide and grow. |
| `snapshot_since_tests::a_folded_link_keeps_its_ref` | It computes `ref + 11` from the first ref. Another client takes ids in between. |
| `server::open_shares_the_http_cache_between_opens_and_fresh_does_not`, `server::storage_gets_sets_and_clears_with_secrets_redacted` | They pass with `--test-threads=1` (106 passed). Run in parallel in one host with one data folder, they fail. Hypothesis: the shared `default` disk profile and host-wide network client. Not proven. |

No test was edited to pass.

## Not measured
Cost rows for the parent: idle memory of the thin client, added time per call, first-open delay, CPU of 8 idle sessions (`parallel::wake`). The new code in the pool thread start is one call of `has_own_folder` per thread start.
