# The cache keeps replies to CORS requests

Date: 2026-12-29. Code: `crates/net/src/http.rs`. Tests: `http_cors_cache_tests.rs`, `browser_fetch_cache_tests.rs`.

## Problem

A request with an `Origin` header never used the cache. That is each font and each `fetch` or XHR GET of another origin. A page that
asked for one file ten times sent ten requests, also when the reply said `max-age=3600`.

## Change

Such a reply is stored under a key of its own: the URL, the origin, and whether the request may send cookies. So a reply to one origin
answers no other origin and no request without CORS. The caller checks CORS for a stored reply too. A request that is not safe (a POST)
removes the plain copy and the copies of its own origin.

Modules of another origin still go to the network each time.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of main `e0e80fa2a` and of this branch on it. A page of
one origin loads files of another, 100 ms for each reply, `max-age=3600`. It is opened twice in one run. 5 runs, median (lowest to
highest). The numbers are for the second visit; the instructions are for both visits.

| Files                     | before                       | after                     | requests | M instructions |
| ------------------------- | ---------------------------- | ------------------------- | -------- | -------------- |
| 10 `fetch` calls in a row | 1,205.7 (1,205.1 to 1,206.3) | 203.1 (202.8 to 203.8) ms | 11 to 1  | 21.52 to 18.15 |
| 6 fonts                   | 406.1 (404.5 to 416.5)       | 204.7 (204.5 to 212.0) ms | 7 to 1   | 80.12 to 78.90 |
| 10 scripts of the page    | 102.7 (102.4 to 103.1)       | 103.0 (102.9 to 103.1) ms | 1 to 1   | 15.86 to 15.92 |

Public sites: theguardian.com, vercel.com and bbc.com, 3 runs each, 4 s for each visit. The second visit shows no clear change: the
runs differ more than the builds.
