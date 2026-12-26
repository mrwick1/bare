# Host death, restart, low memory, status and stop (step 6)

## What changed
- The thin client (`thin.rs`) keeps one state under one lock (`Link`): the connection, the open calls, the requests that have no effect, the session names, the death times.
- The host dies in a call: each open `tools/call` gets the error "the browser ended; the input may have been sent; look at the page before a repeat". The client never sends a call again.
- An open `initialize`, `ping` or `tools/list` is sent again to the new host. This also happens when no later request comes (a thread ends the dead connection and starts the host again at once). A hang that the first test run found: such a request waited for a next request that never came.
- The next request starts a new host. The hello lists the sessions that ended; the new host says "the session ended with the browser; open it again" for them, until the agent opens that name again.
- The hello carries `more_tools` of the agent. A new host shows the whole tool list at once and does not send a second `tools/list_changed`.
- 3 deaths in 60 s: the client serves in its own process (`Lines` feeds `client::serve`). The `open` receipt says `host: not used: the host ended 3 times in a minute`. A stop by `--host-stop` is no death.
- `open` is refused in a host when free memory is under 512 MiB (`LOW_MEMORY_KIB`). Other tools still work. `BARE_MCP_HOST_MEM_KIB` replaces the number (a test hook; it goes to the unit).
- `bare-mcp --host-status`: version, pid, clients, memory, how the host started (`systemd`, `session` or `by hand`). It is no client and starts no host.
- `bare-mcp --host-stop`: no new client, each client is told (`!stop`) and ends, the profiles are written when the last page of each closes, then the host ends. The command returns when the host has closed its socket.
- `Failure::lost_session` in `recovery.rs`: the new text for a lost session. No tool text changed.

## Tests (real processes, private data and runtime folders)
- `host_death_tests` (design tests 3 and 4): 4 tests. Host `kill -9` in a call: error for the open call, no repeat (the site saw one request), the next call works, the login is kept, the old session name gives the new text. 3 deaths in a minute: own process. Client `kill -9` in a call: the other client's pages go on. The tool list setting survives a new host.
- `host_control_tests`: `--host-status`, `--host-stop` (the profile is on disk afterwards), the low-memory refusal with the number injected.
- Each of the 7 `host_*` test files ran 20 times in a row: 20/20 each. The first 20-run of `host_death_tests` gave 7/20: a hang in a `tools/list` that waited for a reconnect, fixed as above. `host_control_tests` had one flake: `--host-stop` returned before the process was gone; fixed.
- Every file of `crates/mcp/tests` and the bin tests, own process: 65 results, 356 passed, 0 failed.
- The same with `BARE_MCP_HOST=1`, private data and runtime folder for each file: 65 results, 349 passed, 7 failed. The 7 are the tests of the table in `2026-12-26-host-socket.md` (they cannot run through the host; reasons there). `snapshot_since_tests::a_folded_link_keeps_its_ref` and `server::storage_gets_sets_and_clears_with_secrets_redacted` fail in some runs only, from the ref counters and the shared `default` profile of parallel tests in one host.

## Not tested
- An open `ping` or `initialize` in a host that dies (a request with no effect cannot be held open by a test; only the `tools/list` after the death is tested).
- The 20 s wait of `--host-stop` for clients that do not end.
- A host that stops while a client is in a call (the client gets an end of input, and the next request starts a new host).
- The kill of the whole cgroup of the agent that started the host by T3 itself (the scope test uses `systemctl --user stop` of a scope).

## Not measured
Cost rows for the parent: as in `2026-12-26-host-socket.md`.
