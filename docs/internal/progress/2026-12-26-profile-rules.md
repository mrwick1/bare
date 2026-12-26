# Rules that protect a shared login, and the `profiles` tool

Step 3 of `design-shared-profiles.md`.

## What changed

- `open state=` with no `profile`, and `ensure_session`, run in memory. They never touch `default`. (`ensure_session` has no `profile` argument.)
- `open state=` with a named profile works as before while no other session uses it. Else it gives an error that says another session uses the profile and names `profile_mode=memory`.
- `storage action=clear` of `local` or `cookies` gives the same error while another session uses the profile. `area=session` is always allowed.
- New tool `profiles`, in the core list. It gives, per directory of the profiles folder: name, sites (cookie domains) with an unexpired or session cookie, last use, and the sessions of this process that use it. It never gives a cookie name or value. The text says a cookie is not proof of a valid login. A damaged profile is one line with the error.
- `profiles` reads files only (`profile::summarize`). It takes no lock and makes no file or directory. A profile that this process has open gives its live cookies (`Profile::joined`).
- The receipt of `open` says `profile NAME (shared with N sessions)` or `profile NAME (new, empty)`. N counts the other sessions. "New" means the directory holds nothing but `profile.lock`. The line of `close` stays `profile NAME`.
- A process-wide count of sessions by profile directory (`ProfileUse`) backs the rules. A claim ends with its session. The check and the claim happen under one lock.
- Tool descriptions and the module comment are updated. To stay inside the 24500-character budget, the `open` and `emulate` descriptions no longer list the emulation fields (the input schema still does).

## Tests

- New `crates/mcp/tests/profile_rules_tests.rs` (6): one test for each rule, the receipt, and a `profiles` reply that has no cookie name or value, no lock file in a profile nobody opened, a damaged profile and a profile that another process holds.
- `tool_tiers_tests.rs`: the core list has `profiles`; the tool count is 24.
- `wake_tests.rs`: the new argument of `start`.
- The new file ran 10 times in a row. All passed.
- These fail on the base commit too, so they are not from this change: `open_data_tests` (`open_of_a_data_url_that_is_not_a_page_fails_with_the_reason`), `open_file_tests` (2), `server.rs` (2).

## Not tested or not changed

- A tab (`NAME~2`) has no claim. `storage clear` in a tab is not refused.
- `profiles` counts sessions of this process only. Another process is not known.
- Cost rows: none expected. The change is in the tool layer, not on the page path.
