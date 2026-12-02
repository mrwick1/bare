## OFS-19: one rendered match among hidden twins, and step syntax errors (2026-11-17)

Addresses beta ticket OFS-19. Main already has `nth=N`. This change adds what was missing.
- With several matches and exactly one rendered (`Page::visible_box`), the step uses it. Two or more rendered matches with no `nth` stay `duplicate`.
- A step syntax error in `run_steps` is `invalid_arguments` with next_action `correct_arguments`, not `internal`/`diagnose`.
- Tests: `crates/drive/tests/nth.rs`, `crates/mcp/tests/recovery.rs::a_run_steps_syntax_error_is_a_bad_argument`.
- Not tested: the Wikipedia page itself.
