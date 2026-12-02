# Opaque documents, PR d1: the file: document

Design: `../design-opaque-documents.md` (B1), section 6. PRs a, b and c: `2026-12-02-opaque-documents-a.md`, `-b.md`, `-c.md`. This PR opens a `file:` page. The files that the page loads (script, style sheet, image) are PR d2.

## What changed

- `file:` pages are off. `bare-mcp --file-root DIR` or `BARE_FILE_ROOT=DIR` turns them on for the files under DIR. The agent has no tool argument that does it. With no root, `open file:///...` fails with the text "file: pages are off. Start bare-mcp with --file-root DIR, or set BARE_FILE_ROOT=DIR, to open the files under DIR". `bare_drive::set_file_root` is the re-export that `bare-mcp` calls (no new dependency).
- `crates/bare/src/browser_doc_file.rs` (new) holds the rules. The URL path is read as in a URL: `..` stops at the root of the path, a host other than empty or `localhost` is refused, a decoded `/` or NUL is refused, and so is a `.` or `..` written as `%2e`. The file must be under the root by its text, and again after `canonicalize` (a symlink that leaves the root is refused). The text check comes first, so a path outside the root tells nothing about the files there. Only a regular file opens: the path is stat-ed before the open (a FIFO would wait for a writer) and the handle is checked again. The size is at most `max_document_bytes`. The type comes from the extension (html, htm, xhtml, css, js, mjs, json, txt, xml, svg, png, jpg, gif, webp, ico). Any other extension is an error that names it. A folder is an error.
- Implementation choice inside B1: the document gets the base `http://file.invalid/<path>` (`bare_url::FILE_HOST`). `Client::start` refuses it like `opaque.invalid`, through one helper, `bare_url::is_synthetic_host`. The path of the file is the path of the base, so PR d2 can resolve a sibling by `join`, and the network layer still never sees a `file:` URL. Origin, Referer, `Sec-Fetch-Site` and the storage guards of PR a apply with no other change.
- `load_document` reads a file document only for the address bar (`from` is `None`) or a `file:` page, and never for a frame. An http page, a `data:` page and a blank page get an error even if some code path asked for it.
- Navigation: a `file:` page may link to a `file:` URL or to a reference that joins to its own path (`sub/two.html#part`, `../index.html`), and to `about:blank` and http(s). `data:` stays refused. A `//host/x` reference and a backslash are invalid. `parse_target` and `file_relative` in `browser_navigation_url.rs` do this. An http, `data:` or blank page still cannot navigate to `file:` (PR c).
- The "not supported" error now ends with "file (only with --file-root)".

## Deviations and limits

- The file root is one process-wide folder (`OnceLock`), not a field of the session. The user sets it once, in the configuration of the server, so one value is enough and no signature changes.
- The `bare-drive` suite workers are separate processes. They get `BARE_FILE_ROOT` but not the `--file-root` flag.
- A form in a `file:` page cannot submit (to a file or with a query). Only `about:blank` is a form target from an opaque page.
- A `.png` or `.svg` file opened as a page shows one `<img src="file:///...">`. The image does not load until PR d2.
- The Windows rules are in `windows_path`. A test runs them on Linux. Nothing ran on Windows.

## Tests

- `crates/bare/src/browser_doc_file_tests.rs`: 10 tests. They cover the URL and path rules, the Windows rules, the root and each refusal (outside, `..`, missing, folder, unknown type, too big, exactly the limit, no root), a symlink that leaves the root, a FIFO, a file page in a session (opaque origin, scripts, `SecurityError` of storage and cookies), a text file, a missing file, a relative link and back, `about:blank` and back, reload from the file, no file document for an http, `data:`, blank or frame starter, and the base that the client refuses.
- `crates/mcp/tests/open_file_tests.rs`: 3 tests over stdio. No root names both settings. The flag opens its folder and refuses a file outside, `/etc/hostname` and a folder. The variable works too, and a flag with no value is a usage error.
- `crates/mcp/tests/server.rs`: `open_of_a_file_url_fails_at_once_with_the_reason` now reads `--file-root` and `BARE_FILE_ROOT`.
- Existing files run by hand and passing: `browser_doc_blank_tests`, `browser_doc_data_tests`, `browser_doc_nav_tests`, `browser_form_tests`, `browser_link_tests`, `browser_navigation_tests`, `browser_navigation_url_colon_tests`, `browser_navigation_url_protocol_tests`, `browser_navigation_subclass_tests`, `browser_child_blob_tests`, `browser_cors_tests`, `agent_open_tests`, `crates/drive/tests/goto_hash.rs`, `safe_url_data.rs`, and the MCP `open_blank_tests` and `open_data_tests`.

## Cost rows

Base: origin/main `3dbc563a`. New: this branch. Release builds of the examples, `instructions:u`, minimum of 3 runs, glibc. Command:
`tools/js/cost_matrix.sh -a -g 'session_load|loader_load|navigation_load|fetch_load|resources_load' BASE NEW`

40 rows. Mean change -0.003%. Rows over the +0.5% rule under both allocators: 0. Rows that failed: 0. The script ran no jemalloc pass, because no row was over the limit under glibc. `fetch_load` is in the set because `Client::start` now calls `is_synthetic_host` (two string compares) before the tracker list.

| Row | Base | New | Change |
|---|---|---|---|
| resources_load large 1 | 2473698 | 2478413 | +0.191% |
| fetch_load bytes 10 | 31438339 | 31481299 | +0.137% |
| navigation_load iterate 10 | 2729724556 | 2732234899 | +0.092% |
| navigation_load iterate 1 | 277959994 | 278211360 | +0.090% |
| navigation_load url 10 | 1072590813 | 1068733311 | -0.360% |

## Not tested

- Windows (paths, `\\?\`, drives, devices on a real file system).
- Chrome's `Referer` rule and `isSecureContext` for a `file:` page (the design lists them as to verify). Bare sends no `Referer` from an opaque document.
- A file that changes between the stat and the open (the handle is checked again; no test makes the race).
- A relative script, style sheet or image of a `file:` page (PR d2). Today they go nowhere, with no network lookup.

## Noticed, not fixed

- None new.
