# Network control for agents: response bodies and mocked requests

Status: owner approved 2026-12-02, recommendations taken (glob only first; capture off by default; ring 8 MiB and body 1 MiB; MCP tool and step lines in the first build). Build: PR 1 (bodies, #1220) merged; PR 2 (routes) is split: the core in the net client and the tests (this PR), then the `route` tool and steps.

## Problem

An agent that tests a web app with the offstage tools can list requests (`network`) but cannot do two common things:

1. Read the body of a response (or of a request) to check what the API returned.
2. Mock a request: answer a URL with a status, headers and a body, fail it, or slow it. This tests error states, empty states and slow APIs with no backend. Playwright calls it `page.route`, `route.fulfill` and `route.abort`.

This page lists how a request runs today, gives two or three designs for each need, their cost, and a recommendation. Nothing is built.

## Current state

Where a request is made. Every HTTP request of the browser ends in `Client::start` (`crates/net/src/http.rs:932`). The callers, all in `bare` unless noted:

| Kind                                            | Entry point                                          | Call site                                 |
| ----------------------------------------------- | ---------------------------------------------------- | ----------------------------------------- |
| `fetch`, preflight                              | `send_once`, `send_stream_once`                      | `browser_fetch.rs:2488`, `:2489`, `:2691` |
| document, redirects                             | `send_once`                                          | `browser_session.rs:631`                  |
| big document (download page)                    | `send_stream_once`                                   | `browser_session.rs:511`                  |
| script, style sheet                             | `send_stream_cached`, or `send_stream_once` for CORS | `resources.rs:559`                        |
| image                                           | `send_stream_cached`                                 | `images.rs:158`                           |
| service worker script                           | `send_once`                                          | `browser_sw.rs:453`                       |
| download                                        | `send_stream_once`                                   | `downloads/run.rs:181`                    |
| `follow` (`get`, `post`, `send`, `send_stream`) | loops `hop_stream` or `load`                         | `http.rs:687`                             |

`browser_xhr.rs` has no client call of its own. It goes through the `fetch` queue (`browser_fetch.rs`, `Pending::xhr`). WebSocket does not use `start`: it uses `Client::upgrade` (`http.rs:1069`).

The reply cache is read before `start`: `hop_stream` and `load` call `lookup` (`http.rs:773`) and returns a fresh copy with no request. `send_stream_cached` and `get` use the same path. So `start` does not see a request that the cache answers.

Where a body is kept.

- A response body is a `Body` (`http.rs:1842`, `enum Source`) that the caller reads. The net layer keeps no copy. The tape (`Source::Tap`, `http.rs:1900`) copies bytes only when `BARE_NET_RECORD` or `BARE_NET_FILL` is set, and it copies the body before `Content-Encoding` is undone.
- The page keeps a `Response` or `Request` object body in `F::Response(r)` and `F::Request(r)` (`browser_fetch.rs:836`). It counts them in `retained`, with the cap `max_retained` = 64 MiB (`:153`). `max_response_body` is 16 MiB and `max_request_body` 8 MiB. The object lives until the page collects it.
- A request body is `Plan::body`, a borrowed slice, for the length of one `start`.
- The reply cache holds a body up to `MAX_CACHE` = 64 MiB in all (`http.rs:64`).
- A timing record (`trace::Rec`, `trace.rs:44`) holds the URL, times, `bytes`, `status` and `error`. It has no body, no method, no kind and no id. It exists only while tracing is on (`trace::begin`, `trace.rs:97`). `bare-drive` turns tracing on (`drive/src/run.rs:409`). The record is pushed when the body is dropped (`impl Drop for Live`, `http.rs:1980`).

The `network` tool (`crates/mcp/src/main.rs:1092`). It calls `History::network` (`drive/src/diag.rs:49`). `History` keeps the last 500 records. A line is `status kind URL bytes ms`. The kind comes from the URL extension (`diag.rs:117`), because a record has no kind. After the lines, `pending` lines list requests still on their way. The MCP server passes every output through `live.red.clean`, which hides secrets.

Replay (`crates/net/src/replay.rs`). `BARE_NET_REPLAY=DIR` makes `start` skip DNS and sockets. `start` builds a `replay::Entry` (status, headers, body, `complete`, `cut`, `error`) from a file, and `Client::replayed` (`http.rs:993`) turns it into `(Response, Body)`. `replayed` also does what a live reply needs: it forgets a cached target after an unsafe method, writes the timing record, undoes `Content-Encoding`, and returns a `Body` over memory. `start` then runs `store_cookies` on the result, so `Set-Cookie` of a replayed reply reaches the jar. The tape is one `Arc<Tape>` that `fork` copies (`http.rs:482`).

Where a client is made for a session. `Session::fork` (`browser_session.rs:716`) makes one `Client` for the session and forks it for the page, its sub-resources, its iframes (`browser_session.rs:1010`), the fetch client (`configure_fetch`, `browser_fetch.rs:2819`; its client comes in `cfg.client`), workers (`browser_worker.rs:190`) and the service worker (`browser_sw.rs:440`). The jar reaches all of them the same way: `use_jar` on the session client, then `fork`. A new field on `Client` that `fork` copies reaches all of them.

## Design 1: read a body

### Tool shape (all options)

`network` keeps its current output and gains:

- A record id: each line ends with ` #N` (a number, from a process counter). It is new text at the end of the line, so a reader of the first words is not affected. No test compares a whole line (checked at build time: the only reader of the lines is the `network` tool of `bare-mcp`).
- `capture=on|off` with `max_bytes` (default 1 MiB for each body) and `url_contains`. While on, the session keeps bodies of requests that match. `capture=off` drops them. The reply says how many bytes are held.
- `body=N` (a record id), `part=response|request` (default `response`), `max_bytes` (default 64 KiB, at most 1 MiB), `offset`. The output is one head line (`#N GET URL status content-type bytes complete|cut|dropped`), then:
  - text types (`text/*`, `application/json`, `application/xml`, `+json`, `+xml`, `application/javascript`, `application/x-www-form-urlencoded`, and any body that is valid UTF-8 with no NUL in its first 4 KiB): the text, cut at `max_bytes` with a line that says how many bytes follow;
  - other types: `binary N bytes fnv1a64=HEX`, no bytes. The hash is FNV-1a that `replay.rs` already has.
- The same text goes through `live.red.clean`.
- A body that was not captured gives an error that names the cause: capture was off, the body was over `max_bytes`, or the ring dropped it.

Step line: `expect response URL_GLOB contains "text"` is out of scope. The agent uses `network body=N` between steps.

### Option A: tap in the net client, armed on demand (recommended)

`Session::fork` gives the session client an `Arc<Capture>`. `fork` copies it. `Capture` has `on: AtomicBool` and a `Mutex<Ring>`.

In `start`, after the body is complete with `Decoded` on top (the text that the page sees, not the wire bytes), `if capture.on()` the body gets a `Source::Capture` wrapper, like `Source::Tap` (`http.rs:1900`). The wrapper copies bytes into a buffer up to `max_bytes`. At the end of the body, or on drop, it moves the buffer into the ring with the record id. The request body is `plan.body`: when it is not over `max_bytes`, `start` copies it into the ring entry at once.

The ring has a total cap of 8 MiB (all bodies) and drops the oldest entry first. Per session, so the cost is at most 8 MiB while on, and 0 when off. A body that was over `max_bytes` stores its first `max_bytes` and the flag `cut`.

- Instructions with capture off: one relaxed load and one branch in `start`, and one pointer copy in `fork`. Hypothesis: under 10 instructions for a request that costs more than 100 000. To measure with the cost rows below.
- Memory with capture off: 0. With capture on: at most 8 MiB, plus the buffer of bodies in flight (at most `max_bytes` each, 1 MiB by default).
- Covers every kind in the table, including documents, scripts, images and service worker fetches that go through the client. A reply that the page cache answers with no request has no body capture, and `network` shows no line for it either (no record).
- The agent must turn capture on before the action. This is the price of the memory rule.

### Option B: spill every body to a temp file

`start` always writes the decoded body to a file in the session temp folder, and the record keeps the path.

- Reads work with no arming. A page that loads 50 MB of images writes 50 MB.
- Cost: one file create and one write for each request, every run, hypothesis: 5 to 20 µs and an extra copy of every body. It breaks the rule that the common path stays unchanged and breaks the memory-first rule for all users, not only the agents that read bodies.
- Rejected.

### Option C: read the body from the page objects

Hook `F::Response` and `F::Request` (`browser_fetch.rs:836`): when the page makes a `Response`, remember a link from the record id to the object.

- It covers only `fetch` and XHR. It misses documents, scripts, images and service workers. The object may be collected before the agent asks. It retains page memory and stays inside `max_retained`, which a hook must not raise.
- The data path needs a host call from the MCP thread into the page thread. It is a new coupling.
- Rejected.

### How long bodies live (Option A)

Until `capture=off`, until the ring drops them, or until the session closes. `browser_open` of a new URL in the same session does not clear the ring, so an agent can read a body after a navigation. A body is never written to disk, never sent to `report` outputs and never part of `save_state`.

## Design 2: mock a request

### Tool shape (all options)

A new tool `route`, with `op` `add` (default), `list`, `remove` and `clear`.

`add` takes:

| Field          | Meaning                                                                                 |
| -------------- | --------------------------------------------------------------------------------------- |
| `url`          | Required. A glob (see "Matching").                                                      |
| `method`       | `GET`, `POST` and so on, or `*` (default).                                              |
| `action`       | `fulfill` (default), `abort` or `delay`.                                                |
| `status`       | `fulfill`: default 200.                                                                 |
| `headers`      | `fulfill`: an object. `content-length` is set by the browser.                           |
| `body`         | `fulfill`: a string, at most 1 MiB.                                                     |
| `body_file`    | `fulfill`: a path. It is read when the route answers, so the route holds no body bytes. |
| `content_type` | `fulfill`: sets the header when `headers` has none.                                     |
| `error`        | `abort`: one of `failed` (default), `refused`, `timeout`, `reset`, `dns`.               |
| `delay_ms`     | `delay`: wait this long, then send the request to the network. At most 30 000.          |
| `times`        | The route answers this many requests, then removes itself. Default: no limit.           |

`add` returns `route #3`. `list` returns one line per rule: `#3 GET https://x/api/* fulfill 500 body=17B hits=2`. `remove` takes `id`. `clear` removes all.

Step lines, in the same words as the other verbs (`steps.rs:249`):

```
route URL_GLOB fulfill [status=500] [header=Name:Value]... [body=TEXT | file=PATH] [type=MIME] [method=GET] [times=N]
route URL_GLOB abort [error=refused] [method=GET] [times=N]
route URL_GLOB delay ms=2000 [method=GET]
unroute [ID | all]
```

The value of `body=` follows the quoting that the step parser has for `key="value"` pairs (`words` in `steps.rs`). Verified at build: the URL is the first word or a quoted text (like `open`), because a URL can hold `=`; the other words are `key=value` pairs. The action word is needed (`route URL fulfill`).

Rules live per session (the live session of the MCP server, or one `bare-drive` run). A session that closes drops its rules. A `browser_open` in the same session keeps them, so one `route` covers a journey with many navigations.

### Matching

- The glob follows Playwright: `**` matches any characters, `*` matches any characters except `/`, `?` matches one character except `/`. Other characters match themselves, case-sensitive. A pattern that starts with `/` matches the path and the query only. A pattern with `://` matches the whole URL, with no fragment. A pattern with neither is the same as a pattern with `**/` in front of it.
- Method: exact, or `*`.
- The last rule that was added and still matches wins. Reason: a test adds a general rule, then a specific one. Playwright does the same.
- Regex is not in the first build. `bare-net` has no regex engine, and the engine that has one (`bare-vex`) is above it. Option: add a small matcher to `bare-net`, or call into Vex. Cost of both: a new engine in the request path with no user yet. The owner decides after the first build, with evidence that glob is not enough.
- The match runs on every request while at least one rule exists. With no rule it does not run.

### Which requests a rule covers

Every request that reaches `Client::start` for a client that has the session routes: `fetch`, XHR, document and redirect hops, script, style sheet, image, preflight, iframes (the client of an iframe is a fork), workers and shared workers, service worker scripts and the `fetch` calls that service worker code makes. A redirect hop is a new request and matches again. A mocked 302 with `Location` therefore works.

Not covered, with the reason: WebSocket (`Client::upgrade` does not call `start`; the reply is a socket, not a body), downloads started by a click (`downloads/run.rs:163` uses `fork_alone`, which is `fork` with new connections, so it keeps the routes (`http.rs:548`); verified by a test in `routes_tests.rs`), DNS prefetch and preconnect (there are none in the browser).

A request that a service worker answers from its own `Response` never reaches the client, as in a real browser. A page that runs through a service worker sees the worker's answer. The route sees the request only when the worker calls `fetch`.

### What the page sees from a mocked answer

- Status, headers and body are as given. `Content-Length` is set. `Content-Encoding` in the headers is honored: the body is then expected to be encoded (the same path as replay, `Client::replayed`). The first build sets no default `Content-Encoding`.
- The answer is not stored in the reply cache and no existing cached copy answers a matching request. `lookup` returns a miss when the request matches a rule. `store` and `keep` are skipped for a mocked answer. A request that matches no rule uses the cache as before.
- `Set-Cookie` of a mocked answer goes to the jar, as it does for a replayed answer (`start` runs `store_cookies` after the answer). A test that wants no cookie sends none.
- CORS. A mocked answer is checked like a real one. For a cross-origin request the page needs `Access-Control-Allow-Origin` in the answer, and the preflight (an `OPTIONS` request made by `preflight`, `browser_fetch.rs:2672`) also goes through the rules. Two rules make this easy:
  - A `fulfill` answer to a cross-origin request with no `access-control-allow-origin` in its headers gets `access-control-allow-origin: <request Origin>` and `vary: Origin`, with `access-control-allow-credentials: true` when the request sent credentials. Reason: the agent mocks the API, not the server's CORS setup. Playwright does the same for a fulfilled request.
  - A preflight that matches a `fulfill` rule (by URL, any method) gets a 204 with `access-control-allow-origin`, `access-control-allow-methods` and `access-control-allow-headers` that echo the request, and `access-control-max-age: 0`. A rule for `OPTIONS` that the agent adds wins over this.
  - Verified at build: the check in `Client::check_embedder_response` and the page read the `Origin` header of the request and `plan.cookies.on` (the credentials mode). `Client::start` reads the same two. A preflight is not a hit and does not use up `times`.
- `abort` makes `start` return an error with the kind that `cause::kind` names (`connect refused`, `connect timeout`, `reset`, `dns`, or a plain `connect failed` for `failed`). The page sees what a real failure gives: `fetch` rejects with `TypeError: Failed to fetch`, XHR fires `error`, a script or image fires `error`. The `network` tool shows the failure line with the kind. A route abort writes a timing record (so `network` lists it).
- `delay` sleeps the worker thread, then runs the normal path (cache, network). At most 2 delayed requests sleep at once per session. A third request waits for a free slot. Reason: the workers are few (`parallel::MAX_WORKERS`), and one that sleeps for 30 s blocks all other loads. Verified: the virtual clock (`vclock.rs`) is a benchmark mode that needs a replay tape, and it has no per-request delay (a task is due at now + `REPLY_MS`). So `delay` sleeps real time in every mode, and the clock waits for the task as for any slow worker.
- A mocked request shows in `network` with its status and the size of the body, with the text ` mock #3` after the size (the route id). Reason: an agent must see that an answer was not real.
- `body_file` is read when the route answers. The path follows the rule of the `upload` verb (verified: `Page::upload` in `control.rs` takes a regular file, and `body_file` takes the same, with a limit of 16 MiB because the page reads at most 16 MiB of a reply; the check runs when the route is added and again when it answers). Reason: a page script can read a mocked body, so a route must not serve a file that the agent could not give to the page by an upload.

### Option 1: rules in the net client, checked in `start` (recommended)

A field `routes: Option<Arc<Routes>>` on `Client`. `fork` copies it. `Session::fork` creates it with the jar (`use_jar`), the same way, so every fork of the session has it. `Routes` has `any: AtomicBool` and `RwLock<Vec<Rule>>`. The MCP tool and the step runner call `add`, `remove` and `clear`.

In `start`, before the tape check (`http.rs:949`):

```
if let Some(r) = &self.routes && r.any.load(Relaxed) && let Some(answer) = r.answer(method, url) { ... }
```

- `fulfill`: build a `replay::Entry` (status, headers, body, `complete: true`) and call `self.replayed(entry, url, plan)`. This is the path replay uses. It makes a `Body` over memory, undoes `Content-Encoding`, writes the timing record and invalidates a cached target after an unsafe method. `start` then runs `store_cookies` as for any reply.
- `abort`: return `Err(Phase(...))` with the right kind. It writes the failure record and the `request_failed` event, as any failure does.
- `delay`: sleep, then fall through to the tape check and the network.
- A mock beats the tape: the agent's rule is explicit.
- `lookup` (`http.rs:773`, called from `hop_stream` and `load`) returns a miss when `routes.matches(...)`. This keeps the cache from answering before `start`.
- A rule that is `times=N` decrements under the write lock when it answers.

Cost:

- No `routes` field set, or `any` false: one load and one branch per request, and one pointer copy per `fork`. Hypothesis: under 10 instructions for each request that costs over 100 000 (hypothesis, not measured: a request that reads a socket and parses a head costs far more than 10). To measure: rows `fetch_load`, `xhr_load`, `resources_load` and `loader_load` of `cost_rows.txt`, under both allocators. `cost_rows.txt` has no row of the net client alone (its header says `https_load` and the other network examples are not in it).
- Memory with no rule: one `Arc<Routes>` for each session (about 80 bytes). Each rule is the glob, the headers and an inline body up to 1 MiB, or only the path for `body_file`.
- One new `Option<Arc>` copy in `fork`: `fork` already copies 15 fields (`http.rs:482`), so the share is small. Hypothesis: +1 atomic add and +1 atomic sub per fork. A page forks a client for each sub-resource (`browser_session.rs:781`, `:862`, `:876`), so the number of forks is the number of requests. To measure.
- With rules: a glob match against each rule for each request, and the cache check twice for a matching URL. Rules are few (a test has 1 to 10), the URL is short. Not on any benchmark path.

It covers every kind with one change, with no per-kind code. It needs one change in `bare-net` (a new file `routes.rs`, about 200 lines, plus about 40 lines in `http.rs`) and about 60 lines in `bare` (`Session::fork`), about 120 in `bare-mcp` and `bare-drive` (tool, steps).

### Option 2: hooks in the page layers

Check the rules in `browser_fetch.rs` (`run_one`), in `resources.rs`, in `images.rs`, in `browser_session.rs` (document) and in `browser_sw.rs`.

- Cost with no rule: the same check, in five places.
- It duplicates the answer building five times, and the next new kind of request is a new place to forget. The cache sits below these layers, so each layer still needs the cache bypass.
- Rejected. Option 1 has one place.

### Option 3: an in-process proxy

The session runs a local HTTP proxy thread that applies the rules, and the client sends requests through it (`proxy_config`, `http.rs`).

- Cost with no rule: none for the client, but a thread and a socket for each session, and every request is an extra hop with a copy of the body.
- Cost of https: the client sends `CONNECT`, so the proxy sees only the host name. It must make a certificate for each host, signed by a CA that the client trusts. That is a TLS interception CA inside the browser: a security risk and new code (certificate creation).
- Rejected.

## Recommendation

Build Option A for bodies and Option 1 for mocks.

- Both put one check in `Client::start`, where every request already goes. No per-kind code.
- Both cost a load and a branch when unused. Nothing is held in memory unless the agent turns it on or adds a rule.
- Option 1 reuses `replayed`, which is tested by the benchmarks, for the answer.

Order of work, two PRs, each under about 900 lines:

1. Record ids, `network capture` and `network body` (Option A).
2. `route` tool, step lines, the cache bypass and the CORS rules (Option 1).

## Tests (for the build)

New files, one for each topic (`<module>_<topic>_tests.rs`):

- `net` `capture_tests`: a fetch body (JSON) is read back by id; a request body is read back; a body over `max_bytes` is cut and says so; a binary body gives size and hash; capture off holds 0 bytes; the ring drops the oldest at 8 MiB.
- `net` `routes_tests`: a mocked 500 reaches the caller; abort fails with the kind; `delay` waits and then reaches the server; `times=1`; last rule wins; the glob forms; a cached URL is not answered from the cache while a rule matches; a mocked answer is not stored in the cache.
- `bare` `browser_routes_tests`: `fetch` of a mocked 500 shows in the page; an aborted `fetch` rejects with `TypeError`; one rule answers XHR and a script; an iframe is covered; a CORS preflight is answered.
- `drive` step test for `route` and `unroute`.
- End to end, headless, on the release `bare-mcp` with a local page.

Cost gate: the `cost_rows.txt` rows of `net` and the fetch path (`fetch_load`, `xhr_load`, `resources_load`, `loader_load`) with no rule and no capture, under both allocators, in a new progress file. The rule: +0.5% per row. A request path that grows more than that with no rule set is a defect of this design.

## Questions for the owner

1. Is glob only acceptable for the first build (regex after evidence)?
2. Is a default of capture off acceptable? The agent must arm it before the action.
3. Does a `bare-drive` journey file need `route` steps in the first build, or only the MCP tool?
4. Is the ring cap (8 MiB) and the per-body cap (1 MiB) right? Hypothesis: yes for E2E.
