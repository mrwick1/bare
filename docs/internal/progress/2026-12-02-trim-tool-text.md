# Shorter text for the six core MCP tools (2026-12-02)

Problem: some hosts load every tool text into the agent's context. The six core tools (open, snapshot, find, act, step, close) cost 17,510 characters of description and input schema. act alone cost 5,156.

Change: shorter descriptions and argument descriptions in `crates/mcp/src/main.rs` and `crates/mcp/src/emulation.rs`. No argument, type, enum or behavior changed. One valid `expect` example stays on act.

Measured through offstage over MCP stdio (description + input schema, characters; offstage adds a `screen` argument of about 115 characters to each browser tool):

| | Before | After |
|---|---|---|
| six core tools | 17,510 | 11,952 |
| browser_act | 5,156 | 2,982 |

Bare alone: six core tools 11,257, act 2,867. New test `crates/mcp/tests/tool_text_size_tests.rs` fails above 11,300 and 2,900, which keeps the offstage totals under 12,000 and 3,000.

Tests: `tool_text_size_tests`, `emulation_texts_tests`, `open_text_tests`. Cost gate: no engine path changed, so no cost row applies.

Not tested: how a model uses the shorter text on real tasks beyond one find, click and expect run.
