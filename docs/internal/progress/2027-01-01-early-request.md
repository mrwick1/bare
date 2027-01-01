# A plain request does not wait for the revocation check

On the first visit to a site, TLS waited for the revocation list (CRL) of the certificate before the page request went out. The owner chose
on 2027-01-01 to send the request at once, and to read no byte of the reply before the check passes.

## Design

- `client::connect_early` ends the handshake while the check still runs. The stream keeps the check as a `Hold`. Each read waits for it.
- Only a request that is `Plan::early` goes out before the check ends: a GET with no cookie, login, body, validator or query string, and with
  no header but the ones that the browser sets. A `Referer` with a query string also waits.
- HTTP/2: the reader thread waits before its first read. Another request on the connection waits, unless it is plain too.
- WebSocket requests wait in the handshake, as before.
- The check, its 3 second limit and the soft fail did not change. A revoked certificate gives the same error.

## What a revoked site gets

It can get a plain request: the host and the path, and the headers that the browser sets. Before this change it got nothing after the handshake.
The page gets nothing from it: no body, no cookie, no redirect.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Base f212479ff. Each run is a new process with no
cache. 7 runs of each side, in turns. Milliseconds from `open` until the document has a title and is parsed: median (least-most).

| Site | Before | After |
| --- | --- | --- |
| news.ycombinator.com | 1073 (1027-1078) | 964 (934-1283) |
| rust-lang.org | 357 (345-1694) | 339 (325-366) |
| example.com | 297 (281-639) | 261 (248-294) |
| letsencrypt.org | 486 (395-721) | 475 (310-664) |
| astro.build | 208 (189-371) | 163 (121-715) |
| crates.io | 464 (438-2631) | 392 (378-423) |
| tailwindcss.com | 342 (268-1493) | 279 (217-548) |
| python.org | 609 (580-2050) | 540 (498-726) |
| lobste.rs | 1441 (1423-1934) | 1354 (1294-1683) |
| linear.app | 2939 (2589-3171) | 3076 (2639-3981) |

The gain is one wait for the list, at most the time of the reply. linear.app shows no gain: its spread is larger than the wait.
A list that is in the cache costs no wait, so a second visit does not change.

No cost row covers the network, so no row ran.

## Tests

`crates/net/tests/early_request.rs`, 8 tests against `openssl s_server` with a CRL server that the test holds back. Two changes made on purpose
(each request is early; no read waits) fail 5 tests each. `revoked.badssl.com` fails with the same error text, 3 of 3 runs.
