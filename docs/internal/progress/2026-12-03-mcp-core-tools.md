# MCP: core tools first, the rest behind more_tools

Date: 2026-12-03.

## Why

A host sends the whole tool list to the model with each request. The 23 tools of `bare-mcp` cost 10,567 tokens per request
(Anthropic `count_tokens`, model `claude-sonnet-5-5`). In 48 agent runs of `tools/agent-eval`, agents used 12 tools. They called
`run_steps` 2 times and never called `run_suite`, `emulate`, `route`, `network`, `console`, `notifications`, `storage`, `screenshot`,
`sessions` or `diagnose`.

## What changed

- `tools/list` shows 12 core tools and `more_tools`: open, step, save_state, ensure_session, close, snapshot, act, find, read, links,
  eval, downloads.
- `more_tools` shows every tool from then on, sends `notifications/tools/list_changed`, and names the other tools in its reply.
- `initialize` says `tools.listChanged: true`.
- A hidden tool still runs when a call names it.
- `BARE_MCP_TOOLS=all` shows every tool from the start.
- The `initialize` text names `more_tools`. It no longer names a screenshot as evidence.

## Results

Tool list: 10,567 tokens before, 5,949 tokens after (13 tools).

Agent runs: the 8 tasks of `tools/agent-eval`, `claude -p --bare` with only the Bare MCP tools, 3 seeds, graded by the task checks.
Before = main `355f279c`.

| Model | Build | Pass | Median tokens | Cost |
| --- | --- | ---: | ---: | ---: |
| claude-sonnet-5-5 | before | 24/24 | 68,888 | $0.44 |
| claude-sonnet-5-5 | after | 24/24 | 40,454 | $0.42 |
| claude-haiku-5-5 | before | 24/24 | 77,820 | $0.04 |
| claude-haiku-5-5 | after | 24/24 | 48,040 | $0.03 |

No run called `more_tools`.

Claude Code honors the change: in one run, the agent called `more_tools`, read the tool list again and called `storage`.

## Limits

- Codex and other clients are not tested with `list_changed`. A client that ignores it can still call a hidden tool by its name.
- offstage builds its `browser_*` tools from this list once at start. It must start `bare-mcp` with `BARE_MCP_TOOLS=all` until it
  handles `more_tools`.
- No platform code changed. Windows behaves the same.
