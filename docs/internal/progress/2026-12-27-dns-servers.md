# A silent DNS server costs about a second once

Branch `perf/10wh-dns-servers` (PR 1472), base `2b0c4784`. Round 2 (risk to LOW) is in the sections "Round 2" and below; it replaces the first design where they differ. Code: `crates/net/src/dns.rs`. Tests: `crates/net/src/dns_hedge_tests.rs`.

## Problem

Measured on `2b0c4784` with a fake DNS server in a private network namespace:

- The server answers: the page loads in 29 ms.
- The first of two servers is silent (a VPN that is gone, a dead router): 10.5 s for one new name, 51.3 s for a page with 8 new names.
- The server answers A and drops AAAA (some home routers): the page fails after 10.5 s, although the IPv4 address was there at once.

## Cause

- `ask` tried each server two times, one server after the other, with 5 s for each try. A silent server cost 10 s for each question, for each name.
- `lookup` made an error of A or of AAAA fail the name (`answer?`).
- Nothing remembered that a server was silent.

## Design (after round 2)

Data: one `Try` is one UDP socket, connected to one server, with the open questions (A and AAAA, each with its own random ID). One `Round`
holds the result of each question. `Silent` is the memory of silent servers.

1. **Both questions on one socket, no thread.** The first server is asked in the calling thread, with one socket for A and AAAA. Before, each name made
   one extra thread (AAAA) and two sockets. A thread costs about 100k instructions here (hypothesis for the cause: the allocator makes a cache for each new thread).
2. **Hedge, do not cut.** The first server gets 1 s (`HEDGE`) alone. If a question has no answer then, we ask the next server too and keep listening
   to the first. A thread listens to each server after the first (and to the first, after its 1 s). A thread ends after its own 5 s (`TIMEOUT`) at most.
   With one server nothing changes: one wait of 5 s, two rounds, 10 s for a silent server.
3. **The order of the servers never changes.** The first iteration moved a silent server to the end for 60 s. That can give a different answer than before
   (split DNS: the first server knows internal names, the second does not). Removed.
4. **Authority rule.** An address from any server wins at once. A "no such host" from a later server is held until every earlier server has answered,
   failed or timed out. A "no such host" from the first server is final at once. Alias answers and "no data" are not held. So a slow first server that
   knows a name is never beaten by the "no such host" of the second server. The old code asked the second server only after the first had failed, so the
   second server could never beat an answer of the first.
5. **A family may be late.** When one family has addresses and the other has no answer, we wait `clamp(2 x time of the first answer, 50 ms, 500 ms)`
   (RFC 8305 section 3 names 50 ms as the default for the resolution delay). Then we use the addresses. The first iteration used a fixed 50 ms; a cold AAAA 100 ms
   behind a fast A was lost. Both answers in time: the same list in the same order (A, then AAAA). Alias answers are still followed.
6. **Memory of silent servers (only the wait, never the order).** A server is written down for 60 s (`SILENT_FOR`) when it sent no packet for a whole `TIMEOUT`,
   or when it sent nothing and a later server gave a valid answer. For a written-down server the next server is asked at once, with no `HEDGE` wait.
   The server is still asked first, still gets both questions and is still listened to. Its own valid answer clears the mark. A change of the server list drops
   the memory. A lookup with one server never takes the lock.
7. **Cache time of a partial answer: 30 s (`PARTIAL_TTL`).** An answer with one family only is kept for the smaller of its TTL and 30 s.
8. **SERVFAIL or REFUSED from the first server.** Before: the same server again, then the next one. Now: the next server at once. If all fail, round 2 asks them again.

Rejected: a thread for each question and server (+2.4%, +6% and +14% instructions on pages with 1, 9 and 31 hosts); moving silent servers to the end (item 3);
writing a server down only after a full 5 s (a page with 8 new names took 5.1 s and one with 30 took 5.3 s, because each name in the first 5 s paid the 1 s hedge).

## Round 2: comparison with other resolvers

| Topic | glibc | systemd-resolved | Chrome | RFC 8305 | Here |
|---|---|---|---|---|---|
| Server order | fixed list order; no memory | one "current" server, switches on failure and keeps it | uses the OS or its own list in order | not covered | fixed list order; memory changes only the wait |
| Second server | after the first timed out (5 s, `attempts`) | after the timeout of the current server | tries the next server after a timeout | not covered | after 1 s, while still listening to the first |
| Missing AAAA | the whole lookup waits for both | the answer with addresses is used | A is used when AAAA is late | resolution delay 50 ms | A is used after `clamp(2 x A time, 50 ms, 500 ms)` |
| NXDOMAIN from one server | final at once | final at once | final at once | not covered | final at once from the first server; held for a later one while an earlier one is open |
| SERVFAIL, REFUSED | next server | next server | next server | not covered | next server at once |
| Split DNS | by order only | by routing domains | by the OS | not covered | by order only; an earlier server that answers still counts first |

This table is from memory of those resolvers and their documents. It is not checked against their source in this round (to verify).

Where the new code can differ from the old code on a network where the first server answers in under 1 s: it cannot. The first server is asked first, gets
both questions, and the second server is never asked. Tests: `two_good_servers_get_no_extra_packets` (2 packets), and the `ok` and `ok,ok` rows below (2 packets, 62 for 31 names).

Known difference (documented by `a_slow_first_server_that_says_no_such_host_loses_to_a_fast_second_server_with_addresses`): the first server is slower than 1 s
and says "no such host", and the second server is fast and has addresses. The addresses win. Before, the answer was "no such host". It needs two servers that
disagree about one name and a first server that is slower than the hedge time. The choice is the point of a hedge: the fast answer wins.

## Forged and late answers

The checks stay: the socket is connected to the asked server, so the kernel drops packets from other addresses. The ID and the question must match. A
packet with an unknown ID, or with the right ID and a wrong question, is never taken as an answer. It ends the try of that socket for both open
questions (as before; skipping it instead would let an attacker try about 8 times more IDs in the same time). A random ID for each question, a random port
from the kernel for each socket.

- A forged packet must hit the port and one open ID of the socket of its spoofed server address. Before: 2 sockets with one open ID each, so 2 matches in
  2^32 combinations of port and ID. Now: 1 socket with 2 open IDs, the same 2 in 2^32.
- A packet counts only for the socket of its own address. A late answer of the first server, a forged answer from another port or another address (127.0.0.1 other port, 127.0.0.2, ::1)
  and a wrong ID or question never beat the real answer (tests below, with a poison address 10.0.0.66).
- A wrong ID kills both open questions of that socket. So the random test does not demand an answer from a server that sent a wrong ID.

## Threads

Peak number of threads that the lookups add to their callers, 30 new names at the same time (`threads_of_a_burst_of_30_new_names`, run alone with `--test-threads=1`; measured in round 1):

| Case | Before | After |
|---|---|---|
| one silent server, first 1.5 s | 30 | 0 |
| silent + good server, first 3 s | 30 | 30 (they end after at most 5 s each; before, 10 s) |

On the OK path no thread is made (before: 1 for each name). No thread lives more than 5 s after its query started.

## Results (round 2, final build)

Machine: archMachine, other agents built at the same time, so wall time is an upper bound. Fake DNS servers (`dns.py`) and origin server in a private
user and network namespace. Page: `/page?n=N&kind=js` (N scripts over N new hosts + `foo.test`). Binaries: base = main merged into the branch with the old `dns.rs`
(`2b0c4784` version), new = branch head `Write a silent server down...`. Both release with symbols. 3 runs for each cell. Script:
`~/.cache/10wh/fix/dns-servers/{run.sh,perf.sh,batch.sh,inner.sh,dns.py}`.

### Wall time (ms, the 3 runs) and DNS packets

| Case | Before | After | Packets before / after |
|---|---|---|---|
| `ok`, 1 name | 928 (cold file cache), 60, 26 | 44, 29, 39 | 2 / 2 |
| `ok,ok` | 25, 26, 25 | 25, 22, 33 | 2 / 2 |
| `ok`, 31 names | 49, 52, 51 | 43, 41, 41 | 62 / 62 |
| `silent,ok`, 1 name | 10618, 10513, 10318 | 1078, 1077, 1056 | 6 / 4 |
| `silent,ok`, 9 names | 51497, 51475, 51511 | 1064, 1070, 1054 | 54 / 36 |
| `silent,ok`, 31 names | page not done after 63 s (fail), 3 of 3 | 1262, 1098, 1158 | 70 (at the cap) / 124 |
| `dropaaaa` | page fails after 10591, 10596, 10512 | page loads, 79, 80, 80 | 3 / 2 |
| `silent,silent` (must still fail) | 20816, 20746, 20791 (fail) | 11291, 11589, 11556 (fail) | 8 / 8 |
| `slow300` | 330, 331, 329 | 362, 324, 324 | 2 / 2 |
| `slow2500` | 2532, 2533, 2530 | 2525, 2527, 2524 | 2 / 2 |

`silent,ok` with 31 names: the packet count of "before" stops at 70 because the page failed at 63 s; the page sends 62 questions for new names, so 124 is two
servers asked for each question (one silent, one good). `silent,silent` still fails, now after 11.4 s instead of 20.8 s.
With the 5 s rule (the first round-2 build) the 9-name row took 5.1 s and the 31-name row 5.3 s. The final build is back at about 1.1 s.

### Instructions (`perf stat -e instructions:u`, `ok` case, one server) and peak RSS

| Names | Before (3 runs) | After (3 runs) | Change | Peak RSS before / after (MiB) |
|---|---|---|---|---|
| 1 | 5.471M (5.466 to 5.488) | 5.404M (5.401 to 5.444) | -1.2% | 17.9 / 18.0 |
| 9 | 8.413M (8.139 to 8.605) | 8.229M (8.100 to 8.334) | -2% (inside the spread) | 19.2 / 19.3 |
| 31 | 15.630M (15.252 to 15.971) | 14.743M (13.909 to 15.900) | -6% (inside the spread) | 22.3 / 22.1 |

The first-round numbers (old binary before the merge of main): 5.468M, 8.878M, 17.876M before and 5.396M, 7.756M, 13.930M after. The spread on the rows with more
names is large on this machine (other builds run at the same time). The claim is "not more instructions than before"; the 1-name row is stable.
Peak RSS is the same.

## Tests

New file `dns_hedge_tests.rs`, 40 tests with fake UDP and TCP servers on loopback (the code takes `SocketAddr`, so the tests need no port 53 and no root).
`cargo test -p bare-net --lib dns` gives 44 passed, 2 ignored (`resolves_example_com` needs the network; the thread count test is run by hand). Groups:

- Same as before: both answers in time (order and TTL); two good servers send no extra packet; slow server alone (2.5 s); NXDOMAIN with silence (both orders); an alias with no address; SERVFAIL; a server that always fails; truncated answer to TCP; a refused port.
- Hedge and grace: silent first server; fast second server beats a slow first one; A only; AAAA only; AAAA error; late A; two answers in the same window; a cold AAAA a little after A is kept; short cache time of a partial answer.
- Split DNS: a slow first server that knows the name wins over the "no such host" of the second; the "no such host" of the first stays; a first server that fails (SERVFAIL, garbage, wrong ID) hands over to the second; a later "no such host" waits for a silent first server; the known difference above.
- Forged and late: wrong ID and wrong question; forged answers from another port or address (v4 and v6); wrong and forged answers of one server never beat the real answer of another; a late answer of the first server changes nothing.
- Other transports: an IPv6 server address (::1), with TCP over IPv6 and mixed families; a server that answers garbage (error, no hang).
- All dead: one server fails after 9.9 to 10.9 s (as before), two servers after less than 13 s (before: 20 s).
- Memory: written down when silent while another answers; a slow server is written down only until it answers; expiry and server-list change.
- Random: 100 seeds, 2 or 3 fake servers, delays up to 2.5 s, 10 kinds of act (answer, delay, drop, no such host, slow no such host, SERVFAIL, wrong ID, wrong question, truncate, garbage, forged). The result must be addresses that a good server gave (never the poison address), or "no such host" only when an earlier server could not give addresses, or an error. If the first server answers twice, the result is exactly its answer.

Mutation check: with the hold of a later "no such host" switched off, the split DNS test and the random test (seeds 28 and 37) fail. Reverted.
Run on the old code with only the seam (`servers: &[SocketAddr]`, commit `b3200dd0`): the round-1 tests that name the bug failed there (8 of 28).

## Not tested

- A real resolver (systemd-resolved, a VPN, a home router). Only fakes.
- A server list with 4 or more servers (the random test uses 2 or 3).
- macOS and Windows. The code uses only std. The thread-count test reads `/proc` and is ignored by default.
- A forged-packet test with a real attacker. The argument above is by counting.
- Wall time on a quiet machine.
- ICMP "port unreachable" through a real network path: the test uses a closed loopback port.
- The memory with two processes (it is one `Mutex` per process).
- The comparison table with other resolvers was not checked against their source.

## Noticed, not changed

- A slow but living first server (over 1 s on a cold name) makes the client send one more question to the second server. That is the hedge. It is the only case where the number of queries differs from before on a network where the first server answers.
- A dead first server makes a real "no such host" cost about 5 s (the later server's answer is held until the first times out). Before: 10 s or more.
- `resolve` reads the hosts file and the server list for each cold name (as before).
- `query_tcp` waits up to 5 s to connect and 5 s to read, and the first-server wait does not count it. A truncated answer from a slow server can take 10 s.
- The first-round claim "13% fewer instructions at 8 hosts" was against an older base; the claim now is "not more".
