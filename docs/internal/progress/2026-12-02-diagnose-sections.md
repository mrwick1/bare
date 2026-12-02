# diagnose: render, console and network apart, with a page state

Date: 2026-12-02. Item 8 of the agent-tool discussion.

## Problem
After a locator failed on a page that had rendered, `diagnose` said `network: a request failed` and listed third-party requests. The agent went to the wrong subsystem. The report also had a repeated URL and no page-state check.

## Change
- `crates/drive/src/diag.rs`: `report` prints `state:` and `verdict:`, then three sections (render, console, network), each with its own finding. The verdict reads the render first: a page that rendered is not a network failure when a subresource failed. Failed requests are marked `1p` or `3p`. A first-party URL shows its path only. No query. At most 48 characters of path.
- `state:` is `ready | loading | empty | error(<status>) | blocked(captcha) | login | unknown`, by rules: document HTTP status; a Cloudflare, hCaptcha or reCAPTCHA frame or script on a page that shows 8 items or fewer; a password field on such a page; nothing visible.
- `diagnose` takes `sections` (subset of render, console, network) and `max_items` (default 3).
- `open` and `act` add one `state: X` line when the state is not `ready`.
- A receipt scans the DOM only when the document has 300 nodes or fewer. A bigger page is not a challenge or login page.

## Measured (one run each, local fixtures, `cargo test -p bare-mcp --test diagnose_sections_tests -- --nocapture`)

| Fixture | Before (chars, verdict) | After (chars, state, verdict) |
| --- | --- | --- |
| rendered page, failing third-party image | 411, `network: a request failed` | 332, `ready`, `unclear: the page rendered; ...` |
| 403 document | not measured, `site problem: HTTP 403` | 219, `error(403)`, `site problem: HTTP 403` |
| challenge iframe | not measured, `unclear: no failure seen` | 242, `blocked(captcha)`, `site problem: the page shows blocked(captcha)` |
| empty body | 362, `unclear: nothing, no error` | 224, `empty`, `unclear: the page shows nothing ...` |
| password-only form | not measured, `unclear: no failure seen` | 220, `login` |

Default output stays at or under 1,500 characters (largest fixture: 419). Rows with no before value were not measured on the old build. The old verdict of the captcha row is read from the old test run output. The 394-character before value of a page with six failed images is also from the old run.

## Windows
No platform code. The DOM scan and the rules are the same on Windows.

## Cost gate
No `cost_rows.txt` row covers `crates/drive` or `crates/mcp`, so no row ran. Over-rule rows: none.

## Not tested
- A real Cloudflare, hCaptcha or reCAPTCHA page (the fixture uses an iframe whose request a route mock answers).
- `frame=` argument: no frame work has landed, so it is skipped.
- Offstage's own diagnose wrapper.
- Full `t` run: two tests (`a_click_under_a_cookie_banner...`, `new_tabs_are_named_sessions`) failed once under load and passed alone.
