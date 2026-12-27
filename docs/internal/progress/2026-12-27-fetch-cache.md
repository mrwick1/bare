# fetch and XHR use the HTTP cache (2026-12-27)

## Problem

`fetch()` and `XMLHttpRequest` never used the reply cache. Five `fetch` calls of a URL with `Cache-Control: max-age=3600` made five requests. A `<script>` of the same URL made one. `cache: "force-cache"` changed nothing. `cache: "only-if-cached"` was `Unsupported`.

## Why it was left out

Only a doc comment says it: "Bodies are not cached: the client cache is bypassed" (`browser_fetch.rs`, from the first fetch commit `f5b2d47b`). No design document and no later commit give a reason. The reason that the comment implies (a cached reply to a request with its own headers is not safe, `Plan::cacheable`) does not hold for the rules below: a header that changes the meaning of a reply goes to the network, and the shared cache already handles `Vary`, `no-store`, the cookie jar of the owner and 304.

## Design

One new entry in `bare-net`: `Client::send_once_mode(req, max_body, stream, CacheMode)`. `send_once_or_stream` calls it with `CacheMode::NoStore`, so every other caller is unchanged. It uses the same storage as scripts and styles (`Client::cache`, `store`, `refresh`, `forget`). There is no second cache.

- Modes: `default` (fresh reply answers, stale reply is asked about with `If-None-Match` and `If-Modified-Since`), `no-store` (no read, no write), `reload` (network, then stored), `no-cache` (always asked about; no validator means a plain request), `force-cache` (as `default`, see below), `only-if-cached` (fresh reply, else a network error; `same-origin` mode only, else `TypeError`).
- A reply is stored only as the shared code stores it: status 200, whole body read, explicit `max-age` or a validator, no `no-store`, `Vary` only `Accept-Encoding`. `Age` counts. No heuristic freshness. `Expires` and `s-maxage` are not read (the shared code does not read them): such a reply goes to the network.
- A 304 gives the page a 200 and the stored body (the shared `refresh`).
- A cut body is an error and stores nothing. A body over `max_body` is an error and stores nothing. A stored reply over `max_body` is not given out. A reply that `stream` picks (`text/event-stream`) is not stored.
- A non-GET method that succeeds removes the stored reply (already in `start`, for h1 and h2).
- Only the memory tier is read. The disk tier is not read for fetch: it costs a file open for each reply that is not stored (measured +21% instructions at 100 uncacheable fetches before this change). Fetch still writes through `store`, so a `public` reply goes to disk as for scripts.
- Goes to the network, never reads or writes: credentials off (`credentials: "omit"`, a cross-origin request without credentials), a request header `Authorization`, `Proxy-Authorization`, `Range`, `If-*`, `Cache-Control`, `Pragma`, `Cookie` or `Origin`, a method other than GET, a request that an agent rule matches (the rule wins), a redirect hop that is not a 200.
- CORS: a request to another origin in `cors` mode carries `Origin`, so it never uses the cache. A reply stored by a no-cors `<script>` or `<img>` cannot reach a CORS request. A no-cors `fetch` to another origin uses the cache as an `<img>` does, and the page sees an opaque reply. The COEP check (`check_embedder_response`) runs on a stored reply too.
- Sessions: the stored reply keeps its owner. A reply without `public` or `immutable` answers the jar that stored it only (`Cache::visible`). Test: two sessions with other cookies that share one cache.
- Rejected design: a cache of fetch inside the browser layer (`browser_fetch.rs`). It needs a second store, a second size limit and a second set of freshness rules. Rejected.
- `force-cache`: the standard uses any stored reply, also a stale one. This change uses a fresh one only, and asks about a stale one (owner check: `Lookup::Stale` does not say whether the owner matches). Conservative on purpose. `only-if-cached` with a stale reply gives the network error.

## Measured

Machine: this box, loopback, Python threaded server (`~/.cache/10wh/fix/fetch-cache/srv.py`, `cell.sh`, `page.sh`, `matrix*.sh`). `bare --run`, `BARE_DATA_DIR=` empty. 3 runs per cell (5 for the instruction rows), median, range in brackets. Base: `origin/main` 36c58101, built with symbols. Wall time is an upper bound and is mostly waiting (the server sleeps `rtt` ms for each request). Instructions are `perf stat -e instructions:u`.

`N` sequential `fetch` of one URL with `max-age=3600`, 100 bytes. Server requests: before N, after 1.

| N | rtt | wall before | wall after | instr before | instr after |
|---|-----|-------------|------------|--------------|-------------|
| 5 | 0 | 281 ms | 114 ms | 5321K | 5254K |
| 5 | 50 | 530 ms | 170 ms | 5323K | 5255K |
| 5 | 200 | 1283 ms | 364 ms | 5324K | 5258K |
| 20 | 0 | 956 ms | 130 ms | 6694K | 6293K |
| 20 | 50 | 1936 ms | 180 ms | 6696K | 6295K |
| 20 | 200 | 4902 ms | 314 ms | 6698K | 6299K |
| 100 | 0 | 4196 ms | 107 ms | 13993K | 11794K |
| 100 | 50 | 9234 ms | 173 ms | 14011K | 11802K |
| 100 | 200 | 24242 ms | 294 ms | 14025K | 11817K |

A page that fetches 10 API files in parallel, then the same 10 files again (a reload of the data), 2000 bytes each. Requests: before 20, after 10 (with `max-age=3600`). Without `max-age` (`no-store`): 20 and 20.

| rtt | wall before | wall after | instr before | instr after |
|-----|-------------|------------|--------------|-------------|
| 0 | 870 ms | 459 ms | 6626K | 6646K |
| 50 | 469 ms | 288 ms | 6880K | 6858K |
| 200 | 1226 ms | 752 ms | 6885K | 6861K |

A body of 10 MB, 20 fetches, `max-age=3600`, rtt 0: requests 20 to 1. Wall 287 ms to 229 ms. Instructions 53.2M to 60.1M (+13%). Peak RSS 64 MB to 73 MB. This is the weak row: a hit still copies the body for the page (`unwrap_arc`, `arrayBuffer`), and the cache keeps one copy. The win here is the network and the server, not the CPU of the browser. At a real round trip the 10 MB rows win by the transfer time (not measured).

Uncacheable fetches (instructions, 5 runs, base 36c58101; the rule is +0.5%):

| case | before | after | change |
|------|--------|-------|--------|
| 5 fetches, `no-store` reply | 5320K | 5325K | +0.09% |
| 100 fetches, `no-store` reply | 13950K | 14034K | +0.60% |
| 100 fetches, `max-age=0` reply | 13960K | 14086K | +0.90% |
| 20 fetches of 1 MB, `no-store` | 13774K | 13804K | +0.22% |
| page, 10 + 10 fetches, `no-store` | 6614K | 6631K | +0.26% |

The two 100-fetch rows are over the +0.5% rule. They add about 0.85K to 1.3K instructions for each fetch (the cache lock, the key, `freshness`) in a page that does nothing but fetch. Owner rule (rapid mode): the row goes to `cost-debt.md` by the owner's session. The first version added 27K for each fetch (a disk lookup); the disk read is gone.

The cacheable rows were measured on the build before two small changes (a lazy key and a length switch in the header check). Those changes only lower the cost of the miss path.

A dropped connection in the middle of a body: not a timing row. Tested (error, nothing stored, next request goes to the network). A slow server: tested (250 ms reply, 20 repeats under 100 ms, one request). Old device (`CPUQuota=25%`) and huge input: not run; the win is the removed request, and no code of this change loops over input.

## Tests

- `crates/net/src/http_fetch_cache_tests.rs` (18): modes; no heuristic freshness; `no-store`, `no-cache`, `max-age=0`, `Vary: Cookie`, `Vary: *`, `Vary: Accept`, `Age` over `max-age`; `private` and `must-revalidate`; 304 gives 200 and the stored body; stale with validator replaced; `only-if-cached`; request headers that go to the network; credentials off and an agent rule; POST removes the reply; a reply from `<script>` code answers fetch and the other way round; two jars; dropped body; body over the limit; slow server; redirect and event stream not stored.
- `crates/bare/src/browser_fetch_cache_tests.rs` (9): 5 fetches, XHR and `force-cache` make one request; status, URL and headers of a hit; each mode; `only-if-cached` (needs `same-origin`); replies that forbid storage; `Authorization`, `omit` and POST; another origin goes to the network and the CORS check still runs; a rule beats the cache; two sessions with other cookies; a dropped connection.
- Results: `bare-net` `http::` 115 passed. `bare` `browser_fetch*`, `browser_cors*`, `browser_sw_fetch*` 99 passed, 3 ignored (the ignored ones are old). `browser_xhr*` ran on an earlier build of this change (112 passed with it).
- These tests count work, so they fail on the old code by design (5 requests, not 1).

## Not tested

- HTTPS and HTTP/2 paths (the code is the shared `start`; only loopback HTTP ran).
- The disk tier with fetch (not read on purpose).
- A real site. A real page with a service worker (the worker path uses `send_once`, unchanged).
- `performance` resource entries for a hit: a hit makes no network record, as for scripts. Not checked in the agent network log by a test (the trace is process-wide).
- `Cache-Control` and `Pragma` request headers that the standard adds for `reload`, `no-cache` and `no-store`: not sent (as before).
- A very large number of distinct URLs (the 64 MB limit empties the whole cache, as before).
- Test262 and the WPT counts: not run.

## Noticed

- `Request.cache` has no getter.
- A reply with `Expires` and no `max-age` is never fresh here (also for scripts).
- Cross-origin API fetches (the common case for an app with an API host) still go to the network each time. Chrome serves them from the cache. A follow-up needs the CORS check on a stored reply, and a retry on the network when it fails.
