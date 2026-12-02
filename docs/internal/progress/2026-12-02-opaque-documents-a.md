# Opaque documents, PR a: about:blank and the opaque-origin guards

Design: `../design-opaque-documents.md` (B1). The owner approved it on 2026-12-02 and took the recommendation for every open question.

## What changed

- `about:blank` opens as a document. The document URL stays a string. Code that needs a `Url` gets the synthetic base `http://opaque.invalid/`.
- `Client::start` refuses the host `opaque.invalid` before DNS. The error kind is "blocked". The check is separate from the tracker list, so `BARE_TRACKERS=allow` does not turn it off.
- The origin of an opaque document is "null". An opaque origin equals nothing, not even itself (`Rec::same_origin`).
- No Origin, Referer or `Sec-Fetch-Site: same-*` value carries the synthetic base. `browser_fetch::origin`, `resources::referrer` and `resources::metadata_site` check it.
- `localStorage`, `sessionStorage`, `document.cookie`, `caches` and `BroadcastChannel` throw `SecurityError` on an opaque origin.
- The "not supported" error names the schemes that work: http, https, about:blank.

## Deviations from the design

- No "opaque:" cookie-site sentinel. The site of the synthetic base (`http://opaque.invalid`) is already cross-site to every other site, so `Client` needs no new state.
- `cors_origin` in `resources.rs` is unreachable for an opaque document (it needs `embedder_document`, which only COEP-isolated documents have). It is unchanged.
- The `pushState` origin comparison is unchanged. It compares the new URL with the document URL as before.

## Tests

- `crates/bare/src/browser_doc_blank_tests.rs`: 13 tests. They cover the blank document, the SecurityError of each storage API, two opaque documents that share no storage, no synthetic base on the wire, and an http(s) page that is unchanged.
- `crates/mcp/tests/open_blank_tests.rs`: 2 tests, over stdio on `bare-mcp`.
- Existing test files for navigation, fetch, cors, cookies, storage and the loader were run by hand.

## Cost rows

Machine: this one, idle. Base: origin/main `edf073cf`. New: this branch. Release builds of the examples. Metric: `instructions:u`, minimum of 3 runs, glibc. Rule: +0.5% under both allocators. Command:
`tools/js/cost_matrix.sh -a -g 'session_load|loader_load|fetch_load|navigation_load|web_apis_load|resources_load' BASE NEW`

50 rows. Mean change +0.009%. Rows over the rule under both allocators: 0. Rows that failed: 0.

Largest changes (the others are within +-0.2%):

| Row | Base | New | Change |
|---|---|---|---|
| resources_load small 1 | 7230992 | 7264106 | +0.458% |
| navigation_load url 10 | 1069783846 | 1073409111 | +0.339% |
| navigation_load url 1 | 110394687 | 110036184 | -0.325% |
| resources_load small 10 | 65221810 | 65348989 | +0.195% |
| fetch_load bytes 1 | 7458665 | 7445131 | -0.181% |

No row went over +0.5%, so the script ran no jemalloc pass. The two `url` rows move in opposite directions at 1 and 10 iterations. We read this as noise. We did not repeat them.

## Not tested

- Windows.
- That Chrome returns "" for `document.cookie` on a top-level `about:blank`. Bare throws, as the design says.
- The exact BroadcastChannel SecurityError text. It is from memory.
- That `https_only` mode treats an opaque document like Chrome does.
- Two real opaque documents against each other in one run. The test is at the `Rec::same_origin` level.

## Noticed, not fixed

- `browser_cors_tests::a_simple_cross_origin_get_sends_origin_and_reads_when_it_is_allowed` fails on clean origin/main. The Referer assertion at `browser_cors_tests.rs:46` fails.
