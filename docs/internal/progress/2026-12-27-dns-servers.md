# A silent DNS server costs about a second once

Branch `perf/10wh-dns-servers`, base `2b0c4784`. Code: `crates/net/src/dns.rs`. Tests: `crates/net/src/dns_hedge_tests.rs`.

## Problem

Measured on `2b0c4784` with a fake DNS server in a private network namespace:

- The server answers: the page loads in 29 ms.
- The first of two servers is silent (a VPN that is gone, a dead router): 10.5 s for one new name, 51.3 s for a page with 8 new names.
- The server answers A and drops AAAA (some home routers): the page fails after 10.5 s, although the IPv4 address was there at once.

## Cause

- `ask` tried each server two times, one server after the other, with 5 s for each try. A silent server cost 10 s for each question, for each name.
- `lookup` made an error of A or of AAAA fail the name (`answer?`).
- Nothing remembered that a server was silent.

## Design

Data: one `Try` is one UDP socket, connected to one server, with the open questions (A and AAAA, each with its own random ID). One `Round`
holds the result of each question. `Silent` is the memory of silent servers.

1. **Both questions on one socket, no thread.** The first server is asked in the calling thread, with one socket for A and AAAA. Before, each name made
   one extra thread (AAAA) and two sockets. A thread costs about 100k instructions here (measured as the gap between the two designs; hypothesis for the cause: the allocator makes a cache for each new thread; `perf` shows `jemalloc` cache code on top).
2. **Hedge, do not cut.** The first server gets 1 s (`HEDGE`) alone. If a question has no answer then, we ask the next server too and keep listening
   to the first. We start the next server each second, or at once when one fails. A thread listens to each server after the first (and to the
   first, after its 1 s). A thread ends after its own 5 s (`TIMEOUT`) at most. The first valid answer of each question wins. With one server nothing
   changes: one wait of 5 s, two rounds, 10 s for a silent server.
3. **A family may be late.** When one family has addresses and the other family has no answer after 50 ms (`GRACE`, RFC 8305 section 3), or has an
   error, we use the addresses we have. Both answers in time: the same list in the same order (A, then AAAA). NXDOMAIN is still "no such host". An
   alias with no address is still followed.
4. **Memory of silent servers.** A server that did not send any packet for 1 s while another one answered goes to the end of the order for 60 s
   (`SILENT_FOR`). It is first again after that, or when it answers, or when the server list changes. The memory is one `Mutex<Silent>` for the process.
   A lookup with one server never takes the lock.
5. **Cache time of a partial answer: 30 s (`PARTIAL_TTL`).** An answer with one family only is kept for the smaller of its TTL and 30 s. So a lost AAAA hides
   IPv6 for 30 s, not for the full TTL. The cost is one new lookup each 30 s for such a name. We chose 30 s and not 60 s because the grace time makes the
   new lookup cheap (50 ms in the worst case).
6. **SERVFAIL or REFUSED from the first server.** Before: the same server again, then the next one. Now: the next server at once. If all servers
   fail, round 2 asks them again. This is an improvement, not a copy of the old behavior.

Rejected: a thread for each question and server. It was built first and measured: +2.4%, +6% and +14% instructions on pages with 1, 9 and 31 hosts,
because of the thread cost. The single-socket design is cheaper than the old code (see the table).

## Forged answers

The checks stay: the socket is connected to the asked server, so the kernel drops packets from other addresses. The ID and the question must match. A
packet with an unknown ID, or with the right ID and a wrong question, is an error and is never taken as an answer (this is as before: it ends the try).
A random ID for each question, a random port from the kernel for each socket.

More open queries do not make a forgery easier than today:

- A forged packet must hit the port and one open ID of the socket of its (spoofed) server address. Before: 2 sockets, each with one open ID, so 2 matches in
  2^32 combinations of port and ID. Now: 1 socket with 2 open IDs, so the same 2 in 2^32. The two IDs of a socket are different.
- At most one socket is open for each server and name. The hedge adds sockets for other servers, and a packet counts only for the socket of its own address.
- A packet with an ID that we already answered is skipped. It cannot come before the real answer, so it gives nothing to an attacker.

## Threads

Peak number of threads that the lookups add to their callers, 30 new names at the same time (`threads_of_a_burst_of_30_new_names`, run alone with `--test-threads=1`):

| Case | Before | After |
|---|---|---|
| one silent server, first 1.5 s | 30 | 0 |
| silent + good server, first 3 s | 30 | 30 (they end after at most 5 s each; before, 10 s) |

On the OK path no thread is made now (before: 1 for each name). No thread lives more than 5 s after its query started.

## Results

Machine: archMachine, other agents built at the same time, so wall time is an upper bound. Fake DNS servers (`dns.py`) and origin server in a private
user and network namespace. Page: `/page?n=N&kind=js` (N scripts over N new hosts + `foo.test`). Binaries: old = `~/.cache/10wh/bin/bare-drive`
(`2b0c4784`), new = this branch, release with symbols. 3 runs for each cell. Script: `~/.cache/10wh/fix/dns-servers/{run.sh,perf.sh,batch.sh,inner.sh,dns.py}`.

### Wall time (ms, the 3 runs) and DNS packets

| Case | Before | After | Packets before / after |
|---|---|---|---|
| `ok`, 1 name | 33, 31, 45 | 25, 24, 25 | 2 / 2 |
| `ok,ok` | 31, 24, 23 | 21, 20, 21 | 2 / 2 |
| `ok`, 31 names | 39, 45, 39 | 44, 68, 47 | 62 / 62 |
| `silent,ok`, 1 name | 10518, 10550, 10463 | 1063, 1039, 1027 | 6 / 4 |
| `silent,ok`, 9 names | 51348, 51460, 51497 | 1041, 1093, 1091 | 54 / 20 |
| `silent,ok`, 31 names | page not done after 63 s (fail), 3 of 3 | 1056, 1094, 1069 | 70 (at the cap) / 64 |
| `dropaaaa` | page fails after 10535, 10483, 10495 | page loads, 77, 75, 73 | 3 / 2 |
| `silent,silent` (must still fail) | 20632, 20787, 20833 (fail) | 12390, 12620, 12617 (fail) | 8 / 8 |
| `slow300` | 349, 342, 345 | 332, 329, 325 | 2 / 2 |
| `slow2500` | 2546, 2527, 2522 | 2529, 2536, 2522 | 2 / 2 |

`ok` with 31 names: the spread of the wall times (39 to 68 ms) is the noise of the machine. The instruction counts below are the claim for this row.
`slow2500`: a slow server alone still gives its answer (no hedge with one server).

### Instructions (`perf stat -e instructions:u`, `ok` case, one server) and peak RSS

| Names | Before (3 runs) | After (3 runs) | Change | Peak RSS before / after (MiB) |
|---|---|---|---|---|
| 1 | 5.468M (5.460 to 5.475) | 5.396M (5.395 to 5.412) | -1.3% | 18.1 / 18.1 |
| 9 | 8.878M (8.759 to 9.198) | 7.756M (7.706 to 7.805) | -12.6% | 19.2 / 19.2 |
| 31 | 17.876M (17.795 to 18.040) | 13.930M (13.706 to 14.137) | -22.1% | 22.1 / 21.9 |

The realistic row is a page with 8 new hosts and a server that answers: 13% fewer instructions. The small row (1 name) did not get slower.
The first design (a thread for A and one for AAAA) gave 5.61M, 9.54M and 20.5M: more than the old code. This is why it was replaced.

### Old device: `CPUQuota=25%`, `ok`, 9 names, wall ms

Before 69, 60, 56. After 106, 86, 60. The machine was busy with other builds, and the spread is larger than the difference. Not a claim.
The instruction counts say the new code does less work.

### Silent server with a real answer path

`silent,ok` costs one `HEDGE` for the first lookups that start together. Later names go to the good server first, so they pay nothing (test
`a_silent_server_goes_last_for_a_while_and_then_first_again`). The page with 9 names in the table pays the 1 s once.

## Tests

New file `dns_hedge_tests.rs`, 20 tests with fake UDP servers on loopback (the code takes `SocketAddr`, so the tests need no port 53 and no root):
both answers in time (order and TTL); two good servers send no extra packet; silent first server; slow server alone (2.5 s); fast second server
beats a slow first one; A only; AAAA only; AAAA error; late A with AAAA there; two answers in the same window; short cache time of a partial answer;
NXDOMAIN with silence (both orders); an alias with no address; SERVFAIL from the first server; a server that always fails; wrong ID and wrong question;
truncated answer to TCP; a refused port; the memory of silent servers (end to end and its order, expiry and list change). One ignored test counts threads.

Run on the old code with only the seam (`servers: &[SocketAddr]`, commit `b3200dd0`): 20 passed, 8 failed. The 8 are the ones that name the bug or the speed:
silent first server (10.3 s), fast second server, A only, AAAA only, AAAA error, late A, partial cache time, NXDOMAIN after silence. The rest pass on both.
After the change: `cargo test -p bare-net --lib dns::` gives 30 passed, 1 ignored (`resolves_example_com`, needs the network). `t`: passed.

## Not tested

- A server with an IPv6 address (`[::]` socket). The code is the same as before for the socket, but no test uses it.
- A real resolver (systemd-resolved, a VPN, a home router). Only fakes.
- macOS and Windows. The code uses only std. The thread-count test reads `/proc` and is ignored by default.
- A forged-packet test with a real attacker. The argument above is by counting.
- Wall time on a quiet machine, and the 25% quota row (noise).
- The memory with two processes (it is one `Mutex` per process).

## Noticed, not changed

- A slow but living first server (over 1 s on a cold name) now makes the client send one more question to the second server. That is the hedge.
- When AAAA says NXDOMAIN and A has addresses, the name still fails ("no such host") if the NXDOMAIN comes inside the 50 ms. After the grace time the
  addresses win. This is the old rule for the first case; it is only timing for the second. A server that gives NXDOMAIN for a name with an A record is broken.
- `resolve` reads the hosts file and the server list for each cold name (as before).
- `query_tcp` waits up to 5 s to connect and 5 s to read, and the first-server wait does not count it. A truncated answer from a slow server can take 10 s.
