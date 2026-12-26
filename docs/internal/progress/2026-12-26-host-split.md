# The server splits into a host part and a client part

Step 4 of `design-shared-profiles.md`. No change that an agent sees: the server still serves one client over stdio.

## What changed

- `host.rs` (new): `Host` holds what all clients of one process share. That is the network client (connections, reply cache) and the claims of sessions on profiles (`ProfileUse`, moved from `main.rs`).
- `Shared` (in `main.rs`) is now the state of one client. It lost `net`. It gained `host`, `tag`, `cwd` and `snapshot_all`. `Shared::new` builds it.
- `client.rs` (new): `serve(host, reader, writer, opts)` serves one client over any reader and writer. `main` calls it with stdin and stdout. It runs the old loop: a writer thread, a reader thread, `handle_line`, `shutdown`, and the removal of the temp folders.
- `ClientOpts`: `tag` (temp folder tag), `cwd` (working folder of the agent), `all_tools`, `snapshot_all`, `framed` (the host protocol puts the request id and a tab before each reply line).
- Temp folders are `bare-mcp-<pid>-<tag><what>`. The tag is empty for a stdio server, so the names do not change. A host client has `<n>-`. `scratch::remove_client` removes the folders of one client.
- `BARE_MCP_SNAPSHOT_MODE` and `BARE_MCP_TOOLS` are read for each client, not once for the process.
- `bare_os::ipc::own_folder` (new, Linux): `unshare(CLONE_FS)`, then `chdir`. Each session thread, each one-shot thread and the client loop call it when the client has a working folder. A stdio server has none, so nothing changes.
- `bare-mcp` depends on `bare-os` (a path dependency in the workspace; `Cargo.lock` has one new line).

## Test

- `client_tests.rs` serves two clients in one process: the same session name `main`, the same request ids, and the same relative path `state.json`.
  - Each client sees its own page. A state that client A saves is not known to client B.
  - Each `state.json` is in the folder of its own client. The folder of the process does not change.
  - Closing the session of A leaves the session of B. `sessions` lists the sessions of the caller only.
- `bare_os::ipc` has a test that a thread has its own folder and the process keeps its own.
- The test cannot fail on the old code: the old code has one client for each process. It proves the new `serve`.

## Process globals (crates `mcp`, `drive`, `bare`, `net`, `os`, `observe`)

I found these with `grep` for `static`, `thread_local!`, `OnceLock`, `set_var` and `current_dir`. I read the code of `agent`, `trace`, `parallel`, `PREFLIGHTS`, `doc_file` and the `mcp` ones. The rows for `os`, `observe`, `dns`, `revocation`, `vclock`, `replay`, `blocklist` and `tcp` come from their names, doc comments and the line of the `static`, not from a full read (hypothesis: they are as the table says).

"Client" means: per client now. "Safe" means: all clients share it, and why. "Open" means: shared and a possible problem.

| Global | Where | Status |
| --- | --- | --- |
| `Shared` (saved states, session map, open requests, tool list setting, run counter, threads, closing) | `mcp/main.rs` | Client: one `Shared` for each client |
| Output and the writer thread | `client.rs` | Client |
| Temp folders `bare-mcp-<pid>-...` | `mcp` | Client: the tag `<n>-` is in the name |
| Working folder (relative paths of downloads, uploads, secrets files, state files, `run_suite`) | the process | Client: `own_folder` in each client thread (Linux) |
| `BARE_MCP_SNAPSHOT_MODE` default (`DEFAULT_MODE` `OnceLock`) | `mcp/main.rs` | Client: `Shared::snapshot_all` |
| `BARE_MCP_TOOLS` | `mcp/main.rs` | Client: `Shared::all_tools` |
| `PROFILE_USERS` (claims on profiles) | `mcp/host.rs` | Safe, by design: the rules of section 7.2 count the sessions of all clients |
| Network client (`Host::net`), reply cache, connections | `mcp/host.rs` | Safe: a private reply carries the id of its cookie jar, so another profile never gets it (test 2 of section 11, step 2) |
| `profile::OWNERS` (profile owners) | `bare/profile.rs` | Safe, by design: one owner for each profile directory in the process |
| `agent` thread locals (`POLICY`, `EVENTS`, `FILES`, `POPUP_CALLBACKS`) | `bare/agent.rs` | Client: they are per thread, and a session has its own thread |
| `CANCEL` thread local | `drive/run.rs` | Client: per thread, set for each call by `run_job` |
| `PANIC_AT` thread local, panic hook `Once` | `mcp/main.rs` | Safe: per thread; the hook only records the place of a panic |
| `Redactor` (secrets) | `Live.red` | Client: one for each session |
| Downloads | `Live.dl` | Client: one `Downloads` for each session, in a folder of the client |
| `metrics::LOG` | `mcp/metrics.rs` | Safe: one append-only file with a lock, set by `BARE_MCP_METRICS`; a client with that variable uses its own process (section 8.4) |
| Tool list `TOOLS` | `mcp/main.rs` | Safe: read only after the first call |
| `findrank::MODEL`, `findmodel::MODE`, `snap::ON`, `snap::PATH` | `drive` | Safe: read only after the first call (the last two come from `BARE_*` variables: own process) |
| `snap::NEXT_REF`, `snap::NEXT_DOC` | `drive/snap.rs` | Safe: counters that give unique numbers; a session looks a ref up in its own table |
| `doc_file::ROOT` (`--file-root`, `BARE_FILE_ROOT`) | `bare/browser_doc_file.rs` | Safe: a client with `--file-root` or `BARE_FILE_ROOT` uses its own process |
| `fetch::PREFLIGHTS` | `bare/browser_fetch.rs` | Safe: a preflight has no credentials, and the key holds origin, URL, method and header names |
| `child::NEXT_DOC_NO`, `child::EPOCH` | `bare/browser_child.rs` | Safe: a counter and a start time |
| `downloads::CONNS` | `bare/downloads/run.rs` | Safe: one limit of connections for all downloads of the process |
| `webrtc::TEST`, `web::SEED` | `bare/` | Safe: a test flag, and a seed from `BARE_*` (own process) |
| `parallel` pool, `ON_END` hooks | `net/parallel.rs` | A job carries the log, capture and routes of its spawner. Open: `wake` calls every hook of the process, so one busy WebSocket wakes all sessions (a cost, not a wrong result; section 10 names it) |
| `trace::RECS`, `MARKS`, `PAGE`, `PROBE`, counters | `net/trace.rs` | Client: a session has its own log. `MARKS`, `PAGE`, `PROBE` work only with `BARE_NET_TRACE`: own process |
| `dns::CACHE` | `net/dns.rs` | Safe: public names and addresses |
| `revocation::LISTS`, `tcp::LIMIT`, `blocklist::ON`, `http::ON` | `net` | Safe: public data, or a setting read once from a `BARE_*` variable |
| `vclock::STATE`, `replay::TAPE` | `net` | Safe: off unless `BARE_*` variables turn them on: own process |
| `cookie::NEXT` | `net/cookie.rs` | Safe: a counter for the age of cookies |
| `cold`, `spill`, `pages`, `slab` | `os` | Safe: memory machinery of the process |
| `observe::process` (monitor) | `observe` | Safe: one monitor for the process |
| `set_var`, `current_dir` in the crates | all | None found in `mcp` and `drive`. The new `own_folder` uses `chdir` after `unshare` |

## Not tested

- `bare_os::ipc::own_folder` runs on Linux only. Other systems give an error and never serve more than one client.
- The cost rows: the change adds a field read and one `Arc` clone for each call. The parent should run the MCP call rows (`cost_matrix.sh -g`).
