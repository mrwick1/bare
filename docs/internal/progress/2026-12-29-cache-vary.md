# The cache keeps replies that have a `Vary`

Date: 2026-12-29. Code: `crates/net/src/http.rs`, `crates/net/src/disk_cache.rs`. Tests: `http_vary_tests.rs`.

## Problem

The client stored a reply only when it had no `Vary`, or `Vary: Accept-Encoding`. Many CDNs send `Vary: Origin` or `Vary: Accept` with
each file. One load of 30 public sites asked for 1,594 files. 1,108 of them may be cached. 385 of these (35%, 8.4 of 23.4 MiB) had
another `Vary`, so each visit downloaded them again.

## Change

A stored reply has the values of the request headers that its `Vary` names (RFC 9111 section 4.1). It answers only a request with the
same values. The values include the headers that the client adds itself (`User-Agent`, `Accept-Language`, client hints). There is one
slot for each URL: a reply to other values replaces it. `Vary: *`, `Cookie` and `Authorization` are not stored. The disk format has a
new version, so old entries are not read.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of main `6498178d2` and of this branch on it.

A local page with 40 files, 50 ms for each reply, opened twice in one run. 5 runs, median (lowest to highest):

| `Vary` of the files                   | second visit, before      | after                  | requests, before | after  | M instructions, both visits, before | after |
| ------------------------------------- | ------------------------- | ---------------------- | ---------------- | ------ | ----------------------------------- | ----- |
| `Origin`                              | 654.1 (153.5 to 655.0) ms | 52.9 (52.8 to 53.5) ms | 41 (10 to 41)    | 1 to 5 | 39.41                               | 23.56 |
| `Accept, Sec-CH-Prefers-Color-Scheme` | 654.6 (654.0 to 654.9) ms | 53.5 (53.0 to 54.1) ms | 41 to 45         | 1 to 5 | 39.12                               | 23.77 |
| none                                  | 53.0 (52.9 to 53.4) ms    | 53.4 (53.0 to 53.7) ms | 1 to 5           | 1 to 5 | 30.76 (23.52 to 30.95)              | 30.59 (23.46 to 31.36) |

The instruction counts have two levels, about 23.5 and 31 M, on both builds.

The second visit of public sites, 4 s each, 3 runs, requests and KiB on the wire:

| Site            | before                         | after                          |
| --------------- | ------------------------------ | ------------------------------ |
| theguardian.com | 150, 1,104 (3 of 3)            | 150, 161 (3 of 3)              |
| notion.com      | 80 to 81, 725 to 1,605         | 62 to 67, 1,485 to 1,496       |
| stripe.com      | 373, 4,290 (1 run with a page) | 61 to 66, 1,525 to 1,711 (2)   |

Two runs of stripe.com before and one after gave no requests on the second visit. They are not counted.
