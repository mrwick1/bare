# A failed `open` said ok

- Bug: since `05a07ecd` (2026-12-22) `open` and `goto` in `bare-mcp` answered "ok" for a document that did not load. The error page of the window was on for each live session, also for the sessions of an agent.
- Fix: only the window asks for the error page (`SessionConfig::error_page`, `Page::show_load_errors`). A driver gets the failure and its cause again.
- Five tests in `crates/mcp/tests` failed on main because of it (`server.rs` 2, `open_file_tests.rs` 2, `open_data_tests.rs` 1). They pass now.
- `browser_session_tests` used `zstd` as an unsupported encoding. bare decodes zstd now, so the test uses `compress`.
- New tests: a failed load of a driver is an error, and the window shows the error page in the current page and in a new one.
