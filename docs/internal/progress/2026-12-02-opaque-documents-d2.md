# Opaque documents, PR d2: the files that a file: page loads

Design: `../design-opaque-documents.md` (B1), section 6.2. Earlier PRs: `2026-12-02-opaque-documents-a.md`, `-b.md`, `-c.md`, `-d1.md`. This PR lets a `file:` page load its own scripts, style sheets and pictures from the file root.

## What changed

- A `file:` document has the base `http://file.invalid/<path>` (PR d1). A reference in the page joins to that base, so a sibling file is `http://file.invalid/<dir>/<name>`. The network layer never sees it: `Client::start` refuses the host.
- `browser_loader.rs` has one new function, `get`. It calls `browser_doc_file::subresource` first and `resources::fetch` for everything else. The four call sites of `resources::fetch` in `Net` now call `get`. `subresource` answers only when the document host and the target host are both `file.invalid`. So no other document reads a file, and no other code path needs a check.
- `subresource` reads the file with `read` (PR d1): the same root rule, the `canonicalize` re-check, the regular-file check and the size limit of one resource. The type comes from the extension and must match the load: `text/javascript` for a script, `text/css` for a style sheet. Any other type is the same "content type is not JavaScript" or "not text/css" error as a network reply. The text counts against the total size limit.
- A module script, an `import()` and a preload are refused: `LoadError::File("a module script is not loaded from a file: page")`. The console error names it. Modules need the CORS rules of a network origin, and an opaque document has none.
- Pictures: `images::download` reads a `file:` href when the document is a `file:` document. `Browser::resolve_url` uses `parse_target` for a `file:` document, so an `<img src=pic.png>` and a CSS `url(pic.png)` become `file:///...` hrefs. Before this change `resolve_url` failed for a `file:` document. A picture file that is opened as a page now loads.
- Workers, `fetch` and XHR need no change. A `Worker` and `importScripts` need a strict http(s) URL, and a `file:` href is not one. `fetch` and XHR resolve to `file.invalid`, which the client refuses: `TypeError: Failed to fetch`. A test shows that none of these files is opened.
- `@font-face` is never loaded by Bare today (no font-file loader exists), so it is refused by absence. A test shows that the font file is not opened.
- The label of a script or a style sheet in a diagnostic shows `file:///<path>` and not the synthetic `http://file.invalid:80/<path>`.
- `LoadError` has a new variant, `File(String)`. `resources::decode` is `pub(crate)`.
- Test hook: `browser_doc_file::READ_LOG` (`cfg(test)`) lists the files that `read_in` opened. A test shows that a file was not read by its absence.

## Tests

- `crates/bare/src/browser_doc_file_subres_tests.rs`: 7 tests.
  - A relative script, style sheet and `@import` load and apply (computed `color` and `width`).
  - A script outside the root, with a wrong type, or missing does not run, with a reason for each.
  - A module, `import()`, `fetch`, XHR, a worker and a font face are refused and none of the files is opened.
  - An http page, a `data:` page and `about:blank` never read a file. They ask by the real `file:` URL, by the synthetic base and (http) by a redirect to `file:`. A mutation that dropped the document check made this test fail.
  - `images::load` reads a picture for a `file:` document, and returns nothing for an http document, for no document and for a path outside the root.
  - An `<img>` and a CSS background of a file page load (naturalWidth 3, two pictures done, none failed). A PNG opened alone loads.
  - A path with `%20` decodes for a script as for a document.
- Existing files run by hand and passing: `browser_doc_file_tests`, `browser_doc_blank_tests`, `browser_doc_data_tests`, `browser_doc_nav_tests`, `browser_loader_tests`, `images_blob_url_tests`, `browser_img_tests`, `crates/mcp/tests/open_file_tests.rs`.

## Cost rows

Base: origin/main `d1785f7a`. New: this branch, merged with the same main. Release builds of the examples, `instructions:u`, minimum of 3 runs, glibc. Command:
`tools/js/cost_matrix.sh -a -g 'session_load|loader_load|navigation_load|resources_load|sheets_load' BASE NEW`

38 rows. Mean change -0.019%. Rows over the +0.5% rule under both allocators: 0. Rows that failed: 0. The script ran no jemalloc pass, because no row was over the limit under glibc. The http(s) path pays one string compare of the host in `get` for each fetch.

| Row                         | Base       | New        | Change  |
| --------------------------- | ---------- | ---------- | ------- |
| resources_load small 1      | 7197414    | 7172033    | -0.353% |
| navigation_load url 10      | 1071619843 | 1069064940 | -0.238% |
| navigation_load subclass 10 | 396093845  | 396582746  | +0.123% |
| navigation_load subclass 1  |            |            | +0.090% |
| navigation_load iterate 10  |            |            | +0.078% |

## Not tested

- Windows: a script or a picture under a drive letter, and the device and stream names, on a real file system.
- A file that changes between the stat and the open.
- A `<link rel=icon>` of a `file:` page: Bare loads no icon, so nothing reads it.
- `https_only`: a `file:` page has an `http` base, so a page with `https_only` set refuses its own scripts ("insecure script URL refused"). The design says `https_only` is false for an opaque document. No test sets it.
- Chrome behavior for the CORS error text of a module from a `file:` page (from memory).

## Noticed, not fixed

- `https_only` is not turned off for an opaque document (see above).
