# The limit on new connections counts for each server (2026-12-27)

Base: 2b0c4784. Branch: `perf/10wh-connect-gate`.

## Problem
At most 2 connections were set up at once for a client and all its forks. A slot was held during DNS, TCP connect and TLS. Two hosts that never answer (an ad blocker that drops packets, a firewall, a dead tracker) held both slots until the connect timeout (10 s, 30 s when TLS stalls). No other host could connect. A page with many origins also waited in one queue: 20 origins at 200 ms round trip took 5.0 s, and the ideal is about 1.3 s.

## Cause
`Client::dial` (`http.rs`) entered `Workers::connecting`, one counter (`Gate`, `parallel.rs`), before `open()`. The two reasons for the gate are per server: a burst of SYN packets to one server loses some, and a request that waited finds the h2 session that another request made.

## Design
- `Gate` keeps a count for each `Server` (the key that `dial` already has): `Mutex<HashMap<Server, Entry>>`. Entry: `inside`, `waiting`, `limit`, and its own `Condvar` (all on the one mutex). Limit: 2 for each server, as before.
- Rest state: an entry exists only while a holder or a waiter exists. `Inside::drop` removes it when `inside` is 0 and nobody waits. The map is empty at rest.
- No lost wake-up: `notify_one` on the condition variable of the key. A waiter for server B never takes the wake-up of server A. A woken waiter that finds the slot taken waits again, and the thief wakes the next one when it leaves.
- Panic or error in DNS, TCP or TLS: `Inside` is a guard, so the slot comes back on unwind and on `?`. The lock is never held while user code runs, so it is never poisoned.
- First set-up alone (`lone`, https only). With 2 slots for each server, 20 new h2 origins opened 39 connections (21 before): the two slots of each origin both dialed, and the second connection was useless. This cost +57% instructions at RTT 0. So the first set-up of a new entry to an https server runs alone. When it ends (success or error) the limit is 2 and all waiters wake. An h2 server then serves the waiters from its session: 20 origins, 20 connections. Plain http is not changed. Cost: a new TLS server that speaks only HTTP/1.1 sets up its first connection alone, then two at a time. Measured: +0.1 s for 60 scripts from 1 origin at 50 ms (0.84-0.85 s before, 0.94-0.97 s after) and +0.1 to 0.2 s at 200 ms (3.31-3.47 s before, 3.44-3.65 s after). Servers with only HTTP/1.1 over TLS are rare, and the gain for h2 is 3x to 20x.
- Proxy. `server` already holds the target host with a proxy bit, so a dead target holds only its own slots. The proxy host sees the burst of SYN packets, so `open()` also takes 2 slots of the proxy endpoint (key bit 17) for DNS and TCP connect, and gives them back before the tunnel and TLS. A target that never answers the CONNECT then never holds the proxy slots. WebSocket `open` is not gated (as before).
- Retries. More requests now join the first h2 session through the gate. A joined request had one try less than a request that finds a session at once. When a server closed several sessions in a row, it failed: `goaway_with_a_last_stream_id_runs_the_later_streams_on_a_new_connection` failed 10 of 10 times, and passes 10 of 10 times on the base. So a request that the server did not start now runs again up to 3 times, not once (`MAX_UNPROCESSED_RETRIES`). In these tests 4 requests share a session, so one request can lose 3 times in a row. With a limit of 2, 9 of 25 runs of the GOAWAY tests failed; with 3, none of 60 failed. This is safe for each method, because the server did not handle it. Cost: a server that refuses each request gets a few more tries before the error.
- Total limit. `MAX_WORKERS` (128) bounds the requests in flight, so it bounds the set-ups, and `MAX_PER_SERVER` (6) bounds the h1 sockets for each origin. At the peak, a page with 100 origins and 300 scripts used (peak, sampled every 10 ms from /proc): h2: 230 threads, 200 sockets (before: 215, 202); h1 over TLS: 135 threads, 160 sockets (before: 132, 204). So no new total limit: the peak does not grow, and a dead host cannot take more than the workers that its own requests take (before it took the same workers while it waited at the gate). Chrome allows 256 sockets. Rejected: a global limit of 6 to 8 for set-ups. N dead hosts would fill it again, which is the bug. Rejected: only a higher global number (same reason).

## Result
Machine: archMachine (Ryzen 9 5900HX), shared with other builds while measuring, so wall time is an upper bound. Loopback only. Origin and TLS: node (`~/.cache/10wh/fix/connect-gate/`). Binaries: base `~/.cache/10wh/bin/bare-drive` and this branch, both with symbols and frame pointers. 3 runs for each cell, the range is min-max. Seconds are the run of `bare-drive` (`time %e`), CPU is user+sys of the process.

Dead hosts. A page with 10 async scripts from a new healthy origin and N dead hosts (`mixed`: the dead hosts get a `fetch`).

| dead hosts | drop before | drop after | silent TLS before | silent TLS after |
|---|---|---|---|---|
| 0 | 0.12-0.21 | 0.11-0.12 | 0.17-0.42 | 0.12-0.14 |
| 1 | 0.12-0.30 | 0.12 | 0.27-0.29 | 0.13-0.15 |
| 2 | 0.12-0.14 (race) | 0.12-0.13 | 30.2-30.7 | 0.13 |
| 3 | 10.1-10.2 | 0.13 | 0.13-30.3 (race) | 0.13-0.14 |
| 6 | 20.1-30.3 | 0.13 | 0.13-63.0 (race) | 0.13-0.14 |

The base is a race for 2 and 3 hosts: the real origin takes a slot before or after the dead ones. After the change there is no race: 0.11 to 0.15 s in all 30 runs. With 32 dead hosts: 0.13 to 0.17 s. With 40 the page waits (10 s drop, 30 s silent): that is the window of 32 requests of the page (`AHEAD` of `fetch`), not the gate (see "Noticed").

Origins. 60 scripts, TLS h2, new origins (seconds):

| RTT ms | origins | before | after | CPU s before | CPU s after |
|---|---|---|---|---|---|
| 0 | 1 | 0.04-0.05 | 0.05 | 0.03 | 0.03 |
| 0 | 5 | 0.12-0.17 | 0.05-0.07 | 0.05 | 0.04 |
| 0 | 20 | 0.72-1.05 | 0.11-0.13 | 0.10 | 0.07 |
| 50 | 1 | 0.36-0.47 | 0.24-0.25 | 0.03 | 0.03 |
| 50 | 5 | 0.66-0.78 | 0.34 | 0.06 | 0.05 |
| 50 | 20 | 1.68-1.85 | 0.38-0.51 | 0.12 | 0.07 |
| 200 | 1 | 0.93-0.98 | 0.86-0.94 | 0.04 | 0.04 |
| 200 | 2 | 1.32-1.38 | 1.24 | 0.06 | 0.05 |
| 200 | 5 | 1.77-2.09 | 1.24-1.29 | 0.08 | 0.05 |
| 200 | 10 | 2.90-3.04 | 1.24-1.31 | 0.11 | 0.07 |
| 200 | 20 | 4.89-5.07 | 1.36-1.40 | 0.18 | 0.09 |

The rows for 2 and 10 origins at RTT 0 and 50, and every run, are in `~/.cache/10wh/fix/connect-gate/results/`. The ideal for 20 origins at 200 ms is about 1.2 to 1.3 s.

Instructions (`perf stat instructions:u`, 3 runs each, RTT 0 for 20 and 1 origins, RTT 200 for 100):

| case | before | after |
|---|---|---|
| 1 origin, h2, RTT 0 | 28.87-29.68 M | 29.01-29.41 M |
| 1 origin, h2, 50 ms | 29.91-30.09 M | 29.97-30.02 M |
| 1 origin, h1 over TLS, RTT 0 | 49.53-49.82 M | 49.64-49.96 M |
| 1 origin, plain h1, RTT 0 | 21.18-22.19 M | 21.70-22.79 M |
| 1 origin, plain h1, 50 ms | 25.24-25.36 M | 25.47-25.86 M |
| 20 origins, h2, RTT 0 | 109.6-114.7 M | 107.7-108.7 M |
| 20 origins, h2, RTT 200 | 137.8-150.8 M | 111.3-111.5 M |
| 100 origins, h2, RTT 200, 60 scripts | 353.6-361.6 M | 276.2-276.6 M |

Plain h1 with 1 origin is not equal in instructions: +0.7% at 50 ms (median 25.29 M to 25.47 M, the ranges do not overlap), within the spread at RTT 0. The gate does a few thousand instructions of extra work for each new connection (two `Server` key clones, one `Arc<Condvar>`, four hash lookups; hypothesis from reading the code, not measured). This page has 6 connections, so I expect 20 to 30 K and not the 180 K seen. A different code layout of the new binary is another candidate (hypothesis, not checked). The wall time is equal (0.68-0.75 s before, 0.69-0.71 s after).

Connections: 20 origins give 20 connections after the change (21 or 22 before). The version without the `lone` rule gave 39 and +57% instructions: it was not kept.

Large pages (RTT 200):

| page | before | after |
|---|---|---|
| 100 origins, 60 scripts, h2 | 13.1 s, peak RSS 26.2 MiB | 1.27 s, 31.7 MiB |
| 100 origins, 300 scripts, h2 | 21.4 s, 45.9 MiB | 1.67 s, 45.6 MiB |
| 100 origins, 300 scripts, h1 over TLS | stopped at 60 s (297 connections), 38.8 MiB | 2.10 s (160 connections), 38.5 MiB |

These three rows are 1 run each.

Peak RSS at 20 origins at 200 ms: median 24.6 MiB before, 25.9 MiB after (matrix, 3 runs each). Set-ups wait less now, so more of them are open at one time.

Other cells (3 runs each):
- Plain h1, 1 origin (must not change): 0 ms 0.06-0.68 s before (one slow run), 0.05-0.09 s after; 50 ms 0.68-0.75 s before, 0.69-0.71 s after; 200 ms 2.64-2.69 s before, 2.64-2.65 s after; instructions: see the note above. 5 origins at 200 ms: 1.05 s before, 1.04 s after.
- h1 over TLS, 1 origin: slower by the `lone` rule, see Design (6 connections both).
- Old device (`CPUQuota=25%`, `winhunt.slice`): 20 origins at RTT 0: 0.17-0.25 s before, 0.16-0.28 s after. 100 origins and 300 scripts at RTT 0: 0.84-1.10 s before, 0.96-1.14 s after. The CPU is the limit there, so the change gives no gain and no loss. At 50 ms, 20 origins: 1.31 s before, 0.40-0.46 s after (not a binding quota: it uses 8% of a core).
- Dropped connection in the middle of the page (host dies while the page loads): the `mixed` rows above start the dead fetches before the scripts. The case where an open connection dies is the same code path as an error in TLS or a refused connect: the slot comes back (tests).

## Tests
New files, loopback only:
- `crates/net/src/parallel_gate_keys_tests.rs` (6 tests, `Gate`): at most 2 for one key and an empty map at rest; a full key does not hold another key; a freed slot wakes a waiter of its own key when waiters of another key came first; a slot comes back after a panic; the first set-up of a lone key runs alone and then two run together; a lone key is free after a failed first set-up.
- `crates/net/src/parallel_gate_tests.rs` (3 tests, `Client`): two servers that accept and never answer TLS (2 requests each) do not stop a request to a third server; 8 requests to one silent TLS server: at most 2 sockets open at once and all 8 end with an error (the slot comes back after a failed TLS); 6 requests to a refused port all end.
- `crates/net/tests/proxy_gate_tests.rs` (1 test, child process because `BARE_PROXY` is fixed): through a proxy that never answers the CONNECT of 2 targets, a third target gets its answer.
- `crates/net/tests/h2_node_edge.rs`: a new test, `requests_that_see_several_goaways_in_a_row_still_end`. It is in this file because it needs the node server of the file.
- Run on the base code: the dead-host test and the proxy test fail there (timeout 10 s), the other two client tests pass. On this branch all pass.
- Existing: `~/.cache/10wh/build t` ran `http::` (97), `parallel::` (7) and `tests/h2_node.rs` (4, including `eight_workers_share_one_connection`): all pass.

## Not tested
- Public or staging servers: the SYN burst argument is from the old measurement (6 at once lost 2 to 4). A per-server limit of 2 is the same rule for one server.
- A real proxy (only the fake one in the test).
- IPv6 and a host with many addresses.
- Cost-gate rows and miri: no cost rows were named, and there is no `unsafe` in the change.
- A dropped connection of an h2 session in the middle of the load, other than as an error path.

## Noticed, not changed
- A page with more than 32 dead hosts in `fetch` holds back the later requests: the first 32 queued requests start together (`AHEAD`) and the later ones wait for them (40 dead hosts: 10 s drop, 30 s silent).
- `ws.rs` opens its connection through `open()` with no gate, as before.
- `resources.md` lines about the gate (4150, 4246, 4373) are measurement history from the old design and were not changed.
- One dead host whose `fetch` is not first: DNS (`dns.rs`) still waits 5 s x 2 for a dead name server, see the network hunt report.
