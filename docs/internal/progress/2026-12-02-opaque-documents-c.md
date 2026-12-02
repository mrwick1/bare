# Opaque documents, PR c: navigation rules

Design: `../design-opaque-documents.md` (B1), section 7. PR a (`2026-12-02-opaque-documents-a.md`) and PR b (`2026-12-02-opaque-documents-b.md`) opened `about:blank` and `data:`.

## What changed

- `nu::parse_target` is the parser for a navigation that a page starts: an http(s) URL, or `about:blank`. A `data:` or `file:` target is the `Scheme` error, as before. `location` (href, assign, replace), a link click and a form action use it.
- A form in an opaque page (a `data:` or blank document) does not submit to its own URL. The target `about:blank` is the only one, and it takes no query and no body. Before this change a POST form in a `data:` page asked the session to load the `data:` URL again, so a page started a navigation to `data:`. The new test `a_post_form_in_a_data_page_does_not_load_the_data_url_again` failed on the old code and passes now.
- `Browser::navigate_same_document` reads an opaque address-bar URL with `parse_any`, so `data:...#frag` and `about:blank#frag` stay in the document and keep its state.

## What the tests show for the table

`browser_doc_nav_tests.rs` runs the table of section 7 for each starter (script, link, form) from an http page, a `data:` page and a blank page, to the four targets. The agent row (`open`, `goto`) is covered by PR a and PR b. The `file:` page is a starter only after PR d1.

| Target | From http(s) | From `data:` | From `about:blank` |
|---|---|---|---|
| `about:blank` | goes | goes | goes |
| `data:` | stays | stays | stays |
| `file:` | stays | stays | stays |
| http(s) | goes | goes | goes |

A redirect (`Location`) to `data:`, `about:blank`, `file:` or `javascript:` fails the load. Reload of a `data:` page builds it again from its URL and runs its scripts again (2 requests from the script in 2 loads). Back and forward over an http, a `data:` and a blank entry build each page again, and only the http entry makes a request. `pushState` in a `data:` page takes `#a` and refuses `x.html`, an http URL and a `data:` URL with `SecurityError`.

## Tests

- `crates/bare/src/browser_doc_nav_tests.rs`: 7 tests.
- Existing files run by hand and passing: `browser_form_tests`, `browser_history_state_cap_tests`, `browser_link_tests`, `browser_navigation_tests`, `browser_navigation_subclass_tests`, `browser_navigation_url_colon_tests`, `browser_navigation_url_protocol_tests`, `browser_sw_navigate_tests`, `browser_doc_blank_tests`, `browser_doc_data_tests`, `agent_open_tests`, `browser_child_blob_tests`, `crates/drive/tests/goto_hash.rs`, `safe_url_data.rs`, and the MCP `open_blank_tests` and `open_data_tests`.

## Cost rows

Base: origin/main `a30faa3a`. New: this branch. Release builds of the examples, `instructions:u`, minimum of 3 runs, glibc. Command:
`tools/js/cost_matrix.sh -a -g 'session_load|loader_load|navigation_load' BASE NEW`

26 rows. Mean change -0.005%. Rows over the +0.5% rule under both allocators: 0. Rows that failed: 0. The script ran no jemalloc pass, because no row was over the limit under glibc.

| Row | Base | New | Change |
|---|---|---|---|
| navigation_load url 1 | 109956188 | 110312525 | +0.324% |
| navigation_load route 10 | 479919563 | 481248094 | +0.277% |
| navigation_load route 1 | 51438406 | 51537829 | +0.193% |
| navigation_load url 10 | 1072102185 | 1072930634 | +0.077% |
| loader_load modules 1 | 9048538 | 8995142 | -0.590% |

The code of this PR runs only when a page starts a navigation. The rows do not start one, so we read these changes as noise. We did not repeat them.

## Not tested

- Windows.
- A `<meta http-equiv=refresh>` in a `data:` page. `start_refresh` parses the document URL with `Url::parse`, which fails for `data:`, so no refresh starts. We did not check Chrome's rule.
- `window.open`, `target=_blank` and frames from an opaque page. A `target=_blank` link to `about:blank` navigates the same tab.
- The `file:` rows of the table with a real `file:` page (PR d1).

## Noticed, not fixed

- None new.
