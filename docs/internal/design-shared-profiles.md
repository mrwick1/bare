# Design: a profile that several agents share

Status: approved (owner, 2026-12-26). No code is built yet.
It changes requirement 4 of `design-persistent-profile.md` ("One process per profile at a time") and the MCP transport decision
of 2026-11-10 in `decisions.md` ("No port, no daemon").

## 1. Problem

The owner has several accounts: personal, professional and work. Agents must browse with them, also at the same time. bare has
named profiles, but one session holds a profile alone. Each agent starts its own `bare-mcp`. The second agent on `default` gets an
empty session in memory and is signed out. The second agent on another profile gets an error.

T3's Chrome browser shares a login between tabs. It used about 490 MiB with 2 tabs in one measurement. The owner wants the same
function in bare.

## 2. Requirements

1. Two or more agents use one profile at the same time. All of them see its login.
2. A new cookie or token of one agent is seen by the others at once. No agent overwrites a newer token with an old one.
3. Each agent has its own pages, tabs, `sessionStorage`, session names, logs, downloads and secrets.
4. Two profiles never share a cookie, storage or an HTTP reply.
5. A kill loses at most the last second of storage changes and never damages the profile (as today).
6. An agent that ends, or is killed, does not close the pages of another agent.
7. No service runs when no agent uses the browser. No network port.
8. An agent needs no new step: `open profile=work` is enough.

## 3. Current design

| Part | Where | Today |
| --- | --- | --- |
| Lock | `profile.rs`, `Profile::open` | OS lock on `profile.lock`. A second holder is refused, also in the same process (`HELD`) |
| Saving | `profile.rs`, `Saver` | One per page. It compares six revision counters, and writes at most once a second |
| Live storage | `browser_navigation_storage.rs`, `SharedStorage` | Cookies, `localStorage`, IndexedDB and caches are `Arc<Mutex<..>>`. A tab on another thread shares them live |
| Permissions, service workers | `WebStorage` | `Rc<RefCell<..>>`. A tab on another thread gets a copy |
| Server | `crates/mcp/src/main.rs`, `Shared` | One client per process. One thread per live session. A panic in a call becomes an error reply |

So one process can already share most of a profile between threads. Two things are missing: one owner of the profile, and one
process for all agents.

### Facts checked on 2026-12-26 (archMachine, v0.1.51)

- T3 runs each agent in a systemd scope with `KillMode=control-group`. When the scope stops, all its processes die, also a detached
  one. A process that `systemd-run --user` starts gets its own unit outside that scope.
- Two sessions in one process mix their network logs. Session A listed a request of session B, and B listed nothing. The records are
  in one process-wide list (`RECS` in `crates/net/src/trace.rs`). This is a bug today. With a shared process it would show the
  requests of one agent to another, so it is the first step.
- `BroadcastChannel` reaches only the pages of one top page. bare has no Web Locks (`navigator.locks`).
- `ensure_session` with no `profile` uses the profile `default`, so a test login goes into the owner's real profile.

## 4. How real browsers do it

From general knowledge; the sources were not read again for this document (to verify).

- Chrome: one browser process for each user data directory. A second start finds the lock, passes its request to the first process
  over a socket, and ends. Pages run in separate renderer processes. Cookies and storage have one owner.
- Firefox: one parent process for each profile. Content processes ask the parent for cookies and storage.
- WebKit: one network process owns the data store, and web processes use it.

All of them have one live owner of the storage. None of them lets two processes write the profile files.

## 5. Options

### A. One host process for all agents (recommended)

`bare-mcp` becomes a thin client. It passes the MCP lines to one host over a private Unix socket. The host holds all sessions and all
open profiles. The first agent starts it. It ends after the last agent.

- Data: a map from profile directory to its owner. Sharing uses the `Arc<Mutex<..>>` that tabs use today.
- Cost: O(1) more work per call (one socket write each way). Storage access stays a memory read. One allocator, cache and code image for
  all agents.
- Gain: almost no new storage code, and one place for upgrades. The client does not need to know the tools.
- Risk: an abort of the host (stack overflow, no memory, a bug in unsafe code) ends the pages of all agents. The logins stay on disk.

### B. One host process for each profile

As A, but each profile has its own host. An abort hits only the agents on that profile.

- Cost: one agent can have sessions in several hosts. Session names, saved states, cancellation, `sessions` and the tool list must then be
  joined in the client. The client becomes a second server.
- Most agents use `default`, so most of them share one host anyway. The gain is small at first.
- A can move to B later: the owner and the socket protocol stay the same.

### C. Each agent keeps its process; a broker owns the storage

This is the closest to Chrome. An abort hits one agent only.

- Cost: each process needs a copy of the cookies and `localStorage` with a change feed, and each IndexedDB operation becomes a message. bare
  runs IndexedDB on data in memory, so this needs a new store design. Highest memory: a process and a copy for each agent.
- Revisit when aborts of the host are a real problem.

### D. Each agent keeps its process; they merge the profile files

- Two processes can use one refresh token before the files merge. A site that rotates tokens can then end the login. IndexedDB logs
  have one writer by design. It fails requirement 2. Rejected.

### E. Use T3's Chrome for logged-in sites

- No work in bare, but the memory cost that the owner does not want. It stays the fallback for a site that fails in bare.

## 6. Choice

Option A. It meets all requirements with the least new code and the least memory. Its weak point is the shared abort. A search of the
issue titles found one report of an aborting `bare-mcp` (#580, a stack overflow, closed). Section 8.5 limits the damage.

## 7. The profile owner (in one process)

```
OPEN: Mutex<HashMap<PathBuf, Weak<Owner>>>      replaces HELD

Owner {
  profile: Profile          directory and OS lock
  store:   SharedStorage    cookies, localStorage, IndexedDB, caches, permissions
  workers: Mutex<Vec<SavedReg>>
  saver:   Mutex<Saver>
}
```

- `open` looks in `OPEN` first. When the owner lives, the page joins its store. Else it takes the lock and reads the files.
- Each page holds an `Arc<Owner>`. `Page::tick` calls the saver with `try_lock`, so a page never waits for the write of another page.
  The check stays a compare of counters. The last page that goes writes the rest and frees the lock.
- A tab that a page opens (`NAME~2`) holds the owner too. Today its changes are not saved after its opener closes.
- Permissions become `Arc<Mutex<..>>`. All sessions see a change at once.
- The host keeps one network client, as today. Its reply cache marks a private reply with the id of the cookie jar (`Client::owner_of` and
  `Client::visible` in `crates/net/src/http.rs`), so it does not answer another profile. Sessions of one profile share one jar, so they share these
  replies. Test 2 of section 11 proves both.
- `storage` events already go to every page that shares the store.

### 7.1 Service workers

The live hub holds page objects and stays per session. The owner holds the saved registrations. When a session adds, updates or removes a
registration, it applies that one change to the owner, by scope. A new session starts from the owner's list.

Limit: a live session does not see a registration of another live session until its next `open`. Two sessions on one site each run its worker.

### 7.2 Rules that protect the shared login

- `open state=` and `ensure_session` with no `profile` use memory, not `default`. With a named profile they work as today while no other session
  uses it. Else they give an error, because a saved state would replace live tokens.
- `storage action=clear`, and a removal of cookies, give an error while another session uses the profile. `profile_mode=memory` is the way out.
- A sign-out on a website signs out all agents on that profile, as in Chrome. bare does not stop it.

### 7.3 Limits that stay

- `BroadcastChannel` does not cross sessions, and there are no Web Locks. A site that uses them to let one tab refresh a token can refresh twice.
  The shared cookie jar keeps the newest cookie. Behaviour on Teams and Gmail: to verify in step 7.
- IndexedDB transactions of two sessions have the limits that two tabs have today (`design-indexeddb-store.md`, section 10).

## 8. The host

### 8.1 Start and end

- Socket: `$XDG_RUNTIME_DIR/bare/<hash of the data directory>.sock`. The folder has mode 0700. The host checks the user id of each peer. No TCP.
- The client connects. When there is no host, it starts `bare-mcp --host` with `systemd-run --user`, so the end of one agent does not kill it.
  Without systemd it uses a new session (`setsid`); under a manager that kills the whole group, that host dies with its starter.
- A lock file beside the socket lets one host win a start race. The winner removes a stale socket. The others connect to the winner.
- The host ends 30 s after the last client leaves. It takes the lock before it removes the socket, so a client that arrives then starts a new one.
- When the client cannot reach or start a host in 5 s, it runs the server in its own process, as today, and the receipt of `open` says so.

### 8.2 Protocol

- The first line is a hello: protocol number, version, working folder, `WAYLAND_DISPLAY`, `BARE_MCP_TOOLS`, `BARE_MCP_SNAPSHOT_MODE`.
- Then the client passes MCP lines unchanged. The host puts the request id before each reply, so the client knows which calls are open and does not
  parse large replies.
- The host answers `initialize` and `tools/list`, so an older client works with a newer host and the reverse. With another protocol number the
  client runs in its own process.
- An update of the binary takes effect when the old host ends. `bare-mcp --host-status` shows the version, clients and memory.
  `bare-mcp --host-stop` writes all profiles and ends it.

### 8.3 What belongs to one client

`Shared` splits in two. The host keeps the profile owners. Each connection has its own session names, saved states, open requests, tool list
setting, output, secrets and temp folders (`bare-mcp-<pid>-<client>-...`). `sessions` lists only the sessions of the caller.

Relative paths must work from the folder of the agent. On Linux each session thread calls `unshare(CLONE_FS)` and then `chdir`. The folder is then
its own. This is not enough alone: a pool thread keeps the folder of the thread that started it, and a download, a route `body_file` or an upload reads its path later, on another thread. So a path that outlives the call becomes absolute on the folder of the client (`bare_os::ipc::absolute`), and a pool thread in a host starts in `/`: a path that was missed fails, and never lands in the folder of another agent. A test must prove it for downloads, uploads, routes, secrets files, state files and `run_suite`.

When a client goes, its calls are cancelled, its pages close and its temp folders are removed. Profiles that others use stay open.

### 8.4 Clients that keep their own process

Some settings are for the whole process: `--file-root`, record and replay, the virtual clock, the seed, a proxy. A client uses its own process, as today,
when it has `--file-root` or a `BARE_*` variable that is not on a short list (`BARE_DATA_DIR` with a value, and the two in the hello). So tests and
benchmarks do not change. `bare-drive`, the `bare` window and Windows do not change either: one of them that holds a profile keeps the host out of it.

### 8.5 When the host dies

- Each open call gets an error: the browser ended, the input may have been sent, look at the page before a repeat. The client never repeats a call.
- The next call starts a new host. The old session names give "the session ended with the browser; open it again". The login is still there.
- After 3 deaths in a minute the client uses its own process.
- A page that takes all memory can end the host. `open` is refused with a clear error when free memory is low (`mem_available_kib` exists). A limit for
  each page is not in this design (to verify: what stops a runaway heap today).

### 8.6 Safety

All agents run as the owner's user and can read the profile files today. The host gives them no new right. A rule for actions
(ask before a post, a purchase or a delete) belongs in the agent instructions, not here.

## 9. Tools

- `profiles` (new, in the core list): the names, the sites with a cookie, the last use, and how many sessions use each. No cookie values.
  A site with a cookie is not proof of a valid login, and the reply says so.
- `open profile=NAME`: as today. The receipt says `profile work (shared with 2 sessions)` or `profile wrk (new, empty)`, so a typing error shows.

## 10. Cost targets

Measured before and after on the same idle machine, at least 3 runs each.

| Measure | Target |
| --- | --- |
| Memory of an idle agent (client) | under 4 MiB; today's idle server showed about 9 MiB RSS once |
| Total memory, 4 agents with one page each | not more than 4 separate servers |
| Added time per call | under 1 ms |
| First `open` with no host running | under 150 ms more than today |
| Page cost rows (`cost_rows.txt`, storage group) | within the cost gate |
| CPU of 8 idle sessions, one with a busy WebSocket | not more than 8 separate servers. `parallel::wake` wakes every session of the process, so this can fail; then a wake goes to its own session only |

## 11. Tests

1. Two sessions, one profile: a login in A shows in B. A token that B rotates is the one that A sends next.
2. Two profiles: no cookie, storage or cached private reply crosses.
3. `kill -9` of the host: the profile opens again with the login and loses at most the last second.
4. `kill -9` of one client during a call: the pages of the other client go on.
5. The systemd scope of the client that started the host stops: the host and the other clients go on.
6. Ten clients start at once: one host. A client that arrives while the host ends gets a working session.
7. Two clients with the same session name, request id and relative path do not meet.
8. `state=`, `ensure_session` and `clear` follow section 7.2.
9. Real sites: two T3 threads on one GitHub, Google and Microsoft login at the same time, then a restart. Read only: no send, no post.

## 12. Steps, one PR each

1. The network log belongs to its session (the bug in section 3).
2. The profile owner: shared store, one saver, tabs keep the owner, permissions, service workers.
3. The rules of section 7.2, the `profiles` tool and the receipts.
4. `Shared` splits into host and client parts, still over stdio. No change that an agent sees.
5. The host, the socket and the thin client, off by default (`BARE_MCP_HOST=1`).
6. Death, restart, low memory, `--host-status` and `--host-stop`.
7. The tests on real sites and the cost table. When they pass: on by default on Linux, `decisions.md` and `design-persistent-profile.md` updated, a release.

Steps 1 to 3 already help an agent with several sessions. Steps 4 to 6 give the sharing between agents.

## 13. Not in this design

- LinkedIn: `display: revert-layer` (#1427) and the Google button that does not show.
- Sharing profiles between machines. Encryption on disk (the owner's answer of 2026-11-25 stays: file modes only).
- The host on Windows.

## 14. Decisions of the owner (approved 2026-12-26)

1. A background host that starts with the first agent and ends after the last. This replaces "no daemon".
2. One host for all agents. If it crashes, all agents lose their open pages, but not their logins.
3. `ensure_session` and `state=` stop writing into `default`.
