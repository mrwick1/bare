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
- First set-up alone (`lone`, https only, only for a server that has no idle h1 key). With 2 slots for each server, 20 new h2 origins opened 39 connections (21 before): the two slots of each origin both dialed, and the second connection was useless. This cost +57% instructions at RTT 0. So the first set-up of a new entry to an https server runs alone. When it ends (success or error) the limit is 2 and all waiters wake. An h2 server then serves the waiters from its session: 20 origins, 20 connections. Plain http is not changed. A server that already served an h1 connection has a key in `idle` (the key stays when the last socket leaves), so `dial` does not set `lone` for it: it is known to be no h2 server, and its connections open two at a time. Cost that is left: the first visit to a new origin that speaks only HTTP/1.1 over TLS sets up its first connection alone, one handshake before the second. See "Round 2" for the numbers.
- Proxy. `server` already holds the target host with a proxy bit, so a dead target holds only its own slots. The proxy host sees the burst of SYN packets, so `open()` also takes 2 slots of the proxy endpoint (key bit 17) for DNS and TCP connect, and gives them back before the tunnel and TLS. A target that never answers the CONNECT then never holds the proxy slots. WebSocket `open` is not gated (as before).
- Retries. More requests now join the first h2 session through the gate. A joined request had one try less than a request that finds a session at once. When a server closed several sessions in a row, `goaway_with_a_last_stream_id_runs_the_later_streams_on_a_new_connection` failed 10 of 10 times (it passes on the base). A fixed limit of 3 (commit `524fe4b2`) fixed the test, but it gives each request 4 tries on a server that refuses every stream. The rule now: a request that the server did not start (`h2::Unprocessed`, safe for each method) runs again on a new connection. The first retry is always done. A later retry is done only if the last try made progress: the session had a GOAWAY with last stream id above 0, so the server did work on it. A REFUSED_STREAM, or a GOAWAY with last stream id 0, is no progress. The hard limit is 5 (`MAX_UNPROCESSED_RETRIES`). A session with a GOAWAY or a dead session is never `usable()`, so a retry never goes to a closing session. Load on a server that refuses each stream: see "Round 2".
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

Plain h1 with 1 origin: see "Round 2" for the +0.7% at 50 ms.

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
- h1 over TLS, 1 origin: slower by the `lone` rule in round 1. Fixed in round 2, see "Round 2".
- Old device (`CPUQuota=25%`, `winhunt.slice`): 20 origins at RTT 0: 0.17-0.25 s before, 0.16-0.28 s after. 100 origins and 300 scripts at RTT 0: 0.84-1.10 s before, 0.96-1.14 s after. The CPU is the limit there, so the change gives no gain and no loss. At 50 ms, 20 origins: 1.31 s before, 0.40-0.46 s after (not a binding quota: it uses 8% of a core).
- Dropped connection in the middle of the page (host dies while the page loads): the `mixed` rows above start the dead fetches before the scripts. The case where an open connection dies is the same code path as an error in TLS or a refused connect: the slot comes back (tests).

## Tests
New files, loopback only. Round 1:
- `crates/net/src/parallel_gate_keys_tests.rs` (`Gate`): at most 2 for one key and an empty map at rest; a full key does not hold another key; a freed slot wakes a waiter of its own key when waiters of another key came first; a slot comes back after a panic; the first set-up of a lone key runs alone and then two run together; a lone key is free after a failed first set-up.
- `crates/net/src/parallel_gate_tests.rs` (`Client`): two servers that accept and never answer TLS do not stop a request to a third server; 8 requests to one silent TLS server: at most 2 sockets at once and all 8 end with an error; 6 requests to a refused port all end.
- `crates/net/tests/proxy_gate_tests.rs` (child process because `BARE_PROXY` is fixed): through a proxy that never answers the CONNECT of 2 targets, a third target gets its answer.
- `crates/net/tests/h2_node_edge.rs`: `requests_that_see_several_goaways_in_a_row_still_end`.
- Run on the base code: the dead-host test and the proxy test fail there (timeout 10 s), the other two client tests pass.

Round 2:
- `parallel_gate_keys_tests.rs` (now 7): `a_randomized_run_of_many_threads_and_keys_ends_with_an_empty_map`: 6 seeds, 24 threads, 5 keys, random lone flags, random hold times, panics inside a held slot. It checks that no key has more than its limit inside, that every thread ends (30 s watchdog, so a lost wake-up fails the test), and that the map is empty at the end.
- `parallel_gate_tests.rs` (now 5): `an_ipv6_host_goes_through_the_gate` (`[::1]` and `localhost`; skipped when the machine has no IPv6 loopback); `while_the_first_set_up_to_a_new_server_hangs_the_others_wait_and_then_two_run_together` (8 requests to one TLS server whose first set-up hangs 400 ms).
- `proxy_gate_tests.rs` (now 3, each in a child process): a proxy that closes the connection during set-up gives back every slot (2 waves of 9 requests to 3 targets); a proxy that answers the CONNECT after 300 ms does not hold the 2 proxy slots (the proxy sees more than 2 connections at once).
- `crates/net/tests/h2_node_retry.rs` (5, node server `tools/net/h2_node_edge.mjs`, new options `refuse` and `log`, new route `/die`): a server that says GOAWAY at once on each connection gives 6 connections for 3 GETs and handles none; a POST to it gives 2 connections and is handled never; a server that refuses each stream with RST gives 1 connection for 2 GETs; a session that dies in the middle of 4 slow GETs gives 200 for all and exactly 2 connections; a POST in flight on a dying session is handled once and not sent again.
- All pass on this branch (debug build): `parallel_gate_tests` 5, `parallel_gate_keys_tests` 7, `proxy_gate_tests` 3, `h2_node_retry` 5.
- All test files of `bare-net` that touch connections, whole files: `close_pool` 7, `cookies` 12, `encoding_zstd_tests` 2, `h2_edge` 28, `h2_nginx` 8, `h2_node` 4, `h2_node_edge` 15, `h2_node_retry` 5, `h2_observe` 12, `h2_openssl` 30, `https_openssl` 17, `proxy` (all pass), `proxy_gate_tests` 3, `replay` 4, `request_failed_observe` 2, `worker_session` 1; lib `http::` and `parallel::` 104. No failure.
- The 3 GOAWAY tests of `h2_node_edge` (`a_goaway_for_every_stream_after_this_one_moves_the_session`, `goaway_with_a_last_stream_id_runs_the_later_streams_on_a_new_connection`, `requests_that_see_several_goaways_in_a_row_still_end`): 50 runs in parallel mode and 50 runs with `--test-threads=1`: 0 failures. The whole file 10 times: 0 failures. The machine was shared with other builds during these runs.

## Not tested
- Public or staging servers: the SYN burst argument is from the old measurement (6 at once lost 2 to 4). A per-server limit of 2 is the same rule for one server.
- A real proxy (only fake ones in the tests: dead, slow, dying).
- A host with many addresses (only `::1` and `127.0.0.1` were tested).
- Cost-gate rows and miri: no cost rows were named, and there is no `unsafe` in the change.
- A server that refuses each stream, over a real network (only loopback).
- A first visit to an unseen h1-only TLS origin with a high round trip: its second connection waits for the first handshake (measured only with the page origin as the first one, and with 5 origins, see "Round 2").

## Round 2 (risk of PR #1483 from medium to low)
Same machine, same method. Binaries: base (2b0c4784), `M` (this branch with the 4 files of `crates/net/src` of 2b0c4784, for the cost check) and `after3` (this branch, final). Every run is in `~/.cache/10wh/fix/connect-gate/results/` (`after3.txt`, `cmp*.txt`, `h1multi.txt`).

1. h1-only TLS servers. The first set-up runs alone only for a server with no `idle` key. After any h1 connection to a server, its key stays in `idle`, so the next connections to it open two at a time. The loss in round 1 (+0.1 s at 50 ms, +0.1 to 0.2 s at 200 ms) was not more than one handshake: it is about one handshake of the second connection. I found no other cause. The page origin itself was h1-only and `lone` still applied to it, although the document had come over an h1 connection of that origin. That case is gone. Measured, 1 origin, h1 over TLS, 60 scripts, 6 connections in all runs: 50 ms: 0.88-0.92 s (before 0.89-0.90 s); 200 ms: 3.38-3.42 s (before 3.36-3.61 s). An interleaved run of 5 each at 50 ms shows 0.92-1.25 s after and 0.89-1.15 s before (medians 1.02 and 0.97 s, the machine was loaded); the ranges overlap, so no loss is shown. 5 h1 origins (the page origin and 4 new ones that speak only h1): 50 ms 0.68-0.75 s, before 1.79-1.82 s; 200 ms 2.47-2.51 s, before 6.89-6.90 s. Cost that is left: the first visit to a new h1-only TLS origin that is not the page origin waits for one handshake before its second connection starts. Not measured alone. The h2 gain is kept: 20 origins give 20 connections.
2. Retry rule: see Design. Connections on a server that refuses each stream (node server, loopback, count of connections that the server saw):
   - GOAWAY at once on each connection (last id 0): 2 connections for each request, 0 requests handled. The base (retry once): 2 for each request (from the code, not run). The fixed limit of 3 (`524fe4b2`): 4 for each request (from the code, not run).
   - A POST to that server: 2 connections, handled 0 times.
   - REFUSED_STREAM (RST) for each stream: 1 connection for 2 GETs (the session stays usable, so the retry uses it).
   - A session that dies in the middle of 4 slow GETs: all 4 give 200, 2 connections. A POST in flight is not sent again.
   - The 3 GOAWAY tests of `h2_node_edge`: 100 of 100 runs pass (see Tests). With the fixed limit of 3 it was 60 of 60. With a fixed limit of 2, 9 of 25 runs failed.
3. Plain h1 at 50 ms, +0.7% instructions. Instructions (`perf stat instructions:u`), 14 runs each, interleaved, `M` against `after3`: `M` mean 25.27 M (sd 0.42 M, min 24.50 M), `after3` mean 25.66 M (sd 0.54 M, min 24.96 M). The difference is +1.5%, and its standard error is 0.7%: not far from noise, and not clearly real. The spread inside one binary (up to 7%) is larger than the 0.7% of round 1. Where it comes from: a `perf record` of one run of each binary shows the same share for network code (`bare_net`) in both. The symbols that differ are in the driver loop: `Session::step` calls `Page::url` (`Url::to_string`, `realloc`) at each poll of `expect`, and `after3` shows `thread::sleep` in the profile. So the instruction count follows the number of polls, that is the wall time of the page (hypothesis, from one profile each, not from a count of polls). The gate itself adds about 3 K instructions for each new connection (hypothesis from reading the code), so 18 K for the 6 connections of this page, 0.07%. I did not find a cause in the gate, and I could not show that the difference is zero.
4. Tests: see Tests.
5. Tests of connections and GOAWAY 50 times: see Tests.

Re-measure (3 runs each, `T` of `bare-drive`, `after3`):

| case | result |
|---|---|
| 3 dead hosts, drop | 0.07-0.14 s (base 10.1-10.2 s) |
| 3 dead hosts, silent TLS | 0.13-0.14 s (base 0.13-30.3 s, race) |
| 20 origins, h2, 200 ms | 1.26-1.27 s, 20 connections, 111.3-111.4 M instructions (base 4.89-5.07 s, 137.8-150.8 M) |
| 20 origins, h2, 50 ms | 0.37-0.44 s, 20 connections |
| 1 origin, h2, 200 ms | 0.86-1.02 s (base 0.93-0.98 s) |
| 1 origin, h1 over TLS, 50 / 200 ms | 0.88-0.92 s / 3.38-3.42 s, 6 connections |
| 1 origin, plain h1, 50 / 200 ms | 0.80-0.85 s / 2.64-2.71 s, 6 connections (base 0.68-0.75 s at 50 ms in round 1, which ran on a quieter machine; interleaved 5 runs each: 0.73-0.90 s base, 0.73-1.09 s after) |

Peak threads and sockets: not measured again in round 2. The code that sets them (`MAX_WORKERS`, `MAX_PER_SERVER`) is unchanged.


## Noticed, not changed
- A page with more than 32 dead hosts in `fetch` holds back the later requests: the first 32 queued requests start together (`AHEAD`) and the later ones wait for them (40 dead hosts: 10 s drop, 30 s silent).
- `ws.rs` opens its connection through `open()` with no gate, as before.
- `resources.md` lines about the gate (4150, 4246, 4373) are measurement history from the old design and were not changed.
- One dead host whose `fetch` is not first: DNS (`dns.rs`) still waits 5 s x 2 for a dead name server, see the network hunt report.
