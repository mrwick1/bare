# Worker jobs and tabs keep the rules of their session

2026-12-26. It follows the review of steps 1 to 3 of `design-shared-profiles.md`.

- A worker thread serves the jobs of all sessions. A job used the mock rules (`route`) and the body capture of the session that the thread was made for. Now it uses those of the session that spawned it. The test failed before the fix: session B got the mock reply of session A.
- A tab that a page opened had no claim on the profile of its opener. So `storage action=clear` in a tab removed the logins that another session used, and `profiles` did not count the tab. Now the tab shares the claim of its opener. The claim ends with the last of them. `close` of a tab names the profile.

Tests: `crates/net/tests/worker_session.rs`, `a_tab_holds_the_profile_of_its_opener` in `crates/mcp/tests/profile_rules_tests.rs`.
