# Host, socket and thin client (step 5, stopped)

This step is not finished. A STOP condition of the task occurred: see "Stop".

## What changed
- `bare_os::ipc`: `peer_uid`, `euid`, `detach`, `owner_and_mode`.
- `bare-mcp --host` (`host_server.rs`): socket in `$XDG_RUNTIME_DIR/bare`, folder mode 0700, peer uid check, lock file for the start race, one mutex for the end race.
- Thin client (`thin.rs`, `BARE_MCP_HOST=1`, Linux): starts the host with `systemd-run --user` (fallback `setsid`), pipes stdin and stdout, gives an error for each open call when the host ends.
- `hostmode.rs`: socket paths (FNV-1a of the data folder), eligibility (section 8.4), hello line.
- `open` receipt says `host: not used: <why>` when the host cannot be used.
- Test hook `BARE_MCP_HOST_SYSTEMD_XDG`: a test with a private runtime folder names the real one for `systemd-run`.

## Tests (real processes, private data and runtime folders)
- `host_profiles_tests` (design tests 1, 2): 2 passed.
- `host_start_end_tests` (test 6): 3 passed, one run each. The 20-run check is not done.
- `host_scope_tests` (test 5): 1 passed.
- `host_folders_tests` (test 7): 5 passed, 1 FAILED (downloads).

## Stop
`unshare(CLONE_FS)` does not isolate downloads. A download writes on a pool thread. The pool thread has the working folder of the session thread that started it. Agent B's file went to the folder of agent A (`got (1).txt` in A's `got`).

## Not measured
Cost rows for the parent: idle memory of the thin client, added time per call, first-open delay, CPU of 8 idle sessions.
