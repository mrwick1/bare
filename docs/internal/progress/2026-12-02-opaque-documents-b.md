# Opaque documents, PR b: data: documents

Design: `../design-opaque-documents.md` (B1). PR a (`2026-12-02-opaque-documents-a.md`) added the opaque base and the guards. This PR adds `data:`.

## What changed

- `load_document` builds a `data:` document from its URL, with no request, cookie or redirect. `browser_doc_url::data_document` follows the Fetch "data: URL processor": cut the fragment, split at the first comma, read the media type (`text/plain;charset=US-ASCII` when it is empty, and `text/plain` plus the parameters when it has only parameters), decode base64 or percent. `images::data_url` decodes the body. `blob_document` makes the page from the type, so text shows in a `<pre>`, an image as one `<img>`, and HTML as a page.
- The scheme name is case-blind (`DATA:`).
- A `data:` document gets the opaque base and the opaque origin of PR a. Storage, cookie, caches and BroadcastChannel throw `SecurityError`. A request sends `Origin: null`, no `Referer`, and counts as cross-site.
- `nu::parse_any` keeps a backslash in a `data:` URL (a script holds `\n`). A backslash in any other URL stays gated.
- `safe_url` (`bare_drive::run`) shows the type and the size of a `data:` URL, never the payload. The MCP receipt of `open` uses it.
- The "not supported" error lists `data`.

## The first `#` starts the fragment

`data:text/html,<style>#a{}</style>` is the page `<style>` with the fragment `#a{}</style>`. This is the URL standard and Chrome does the same. A `#` in the page must be written `%23`. The brief's end-to-end example has a raw `#a::before`, so the end-to-end uses `%23a::before`.

## Tests

- `crates/bare/src/browser_doc_data_tests.rs`: 9 tests (spaces, quotes and a fragment; a backslash and an encoded newline; base64, charset, no type; bad URLs; SVG and PNG; `Origin: null`, no Referer, SameSite cookies; a script cannot navigate to `data:`; no request for a relative reference; storage refusals).
- `crates/mcp/tests/open_data_tests.rs`: 2 tests over stdio. The page opens, `getComputedStyle(a, '::before').content` is `"X"`, the receipt has no payload, and a bad URL fails with the reason.
- `crates/drive/tests/safe_url_data.rs`: 2 tests.
- Existing test files run by hand and passing: `browser_doc_blank_tests`, `browser_child_blob_tests`, `browser_child_tests`, `browser_navigation_tests`, `browser_navigation_url_colon_tests`, `browser_navigation_url_protocol_tests`, `browser_navigation_subclass_tests`, `images_blob_url_tests`, `browser_cors_tests`. One PR a test changed: `data:` is no longer an error of `doc_url`, so the test uses `mailto:`.

## Cost rows

Base: origin/main `d203fe03`. New: this branch. Release builds of the examples, `instructions:u`, minimum of 3 runs, glibc. Command:
`tools/js/cost_matrix.sh -a -g 'session_load|loader_load|navigation_load' BASE NEW`

26 rows. Mean change +0.003%. Rows over the +0.5% rule under both allocators: 0. Rows that failed: 0. The largest change is `navigation_load url 10`: 1069172237 to 1072322763 (+0.295%). The row `url 1` is -0.052%, so we read it as noise. We did not repeat it. No row went over the limit, so no jemalloc pass ran.

## Verified against the design's "to verify" list

- The MCP `open` receipt of a `data:` page has no "redirected" note and shows `url: data:<type>,…(N bytes)`.

## Not tested

- Windows.
- A `data:` URL of exactly `max_url_bytes`. The test uses a URL over it.
- `document.contentType` of a plain-text `data:` page is `text/html` in Bare. We did not change it.
- How Chrome reads a trailing-space `data:` URL.

## Noticed, not fixed

- `document.contentType` is `text/html` for a plain-text document that Bare shows as `<pre>` (see above).
