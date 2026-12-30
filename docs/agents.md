# Agents

`bare` is built to be the browser of an AI agent. Two programs give it an interface for agents.

## bare-drive

`bare-drive` runs a **step file**: one step on each line, such as `open URL`, `click`, `type`, `press`, `expect`, `save-state` and `goto`. It finds elements as a user names them (by role and name, label, text or CSS) and waits for conditions with a time limit. Each click and key goes through the same hit testing and input path as a user in the window. The result is JSON with the console, the network requests and captures. Secrets given with `--secrets` show as `[secret]`.

- Headless by default. `--window` shows the page in a window (Wayland, or Cocoa on a Mac).
- `--suite DIR` runs a suite of related tests that share one login in K warm worker processes. A worker keeps its network client and its parse caches between tests, and each test starts with clean storage.
- `--repeat N` runs the steps N times in one process, to find leaks.
- `--profile NAME` keeps the cookies and `localStorage` in a profile on disk, so the next run opens logged in. A value with a path separator is a path. The default is the profile `default` (`~/.local/share/bare/profiles/default` on Linux). When another process holds it, the run is in memory and says so on stderr. An empty `BARE_DATA_DIR` turns profiles off.
- A **journey** is a step file that follows a real task, such as a login or a search. `tools/drive/public/` holds 48 journeys on public sites. `tools/drive/staging-journey.steps` is a login journey with create and delete steps.

Step files and suites can assert these events:

- `expect download bytes=5` checks that a download finished and that its file still has exactly five bytes. Use `--out DIR` so the driver can save the file in `DIR/downloads` or the suite test's output directory.
- `expect tab requested url~"/sign-in"` checks that the page requested a new tab. `expect tab ready url~"/sign-in"` loads the matching request as a headless tab and waits for its document to finish loading. The URL filter applies to the requested URL.
- `expect request url~"/save" method=POST status=201` checks an HTTP response read through the end of its body. Use a separate assertion for the outcome shown by the page. The response can come from the server or an HTTP replay tape.

These assertions use the existing step deadline. They match events initiated since the last action. Append `since=test` to match from the start of the current test. Each suite test has its own event history. The driver's tab assertions require headless mode. These event checks are available in step files and suites, including MCP `run_steps` and `run_suite`.

Use `--failure-bundle DIR` to write a private manifest on failure. Choose a new directory. For a suite, each failed test gets a manifest in its own subdirectory. The manifest records the failed line, action and failure kind, the last usable page status, and up to 16 log levels with step lines. It omits step arguments, URLs, page text, log messages, state files and images. Normal `--out` artifacts follow their existing rules.

For an explicitly exportable controlled fixture, also pass `--export-fixture-tape` and set `BARE_NET_RECORD` to a new directory. This mode disables profiles and requires one run without `--secrets`. The tape can contain raw response bodies and headers. Use synthetic data in every request and response. The private failure bundle copies at most 128 tape files and 16 MiB in total. To replay the original step file offline, set `BARE_NET_REPLAY=DIR/replay` and unset `BARE_NET_RECORD` and `BARE_NET_FILL`.

## bare-mcp

`bare-mcp` is an MCP server over stdio. It uses `bare-drive`, so an agent gets the same input path. Its tools:

| Tool | Purpose |
| --- | --- |
| `open`, `close`, `sessions` | Start, end and list live sessions. Sessions run side by side. |
| `snapshot`, `find`, `read`, `links`, `screenshot` | Inspect the page: an outline with element refs, matches by role and name, text, URLs, a picture. |
| `act`, `step` | Click, type, select, check, press and upload. `step` runs more step lines and `expect` lines. |
| `eval`, `console`, `network`, `storage`, `downloads` | Read page state, logs, requests, storage and downloads. |
| `ensure_session`, `save_state` | Keep a logged-in state in memory or in a file, and log in again only when a check fails. |
| `run_steps`, `run_suite` | Run a whole step file or a suite. |
| `diagnose` | Say whether a failure is a site problem, a gap in `bare`, or a network problem. |

`act` returns `action_status`, `page_status` and `verification`. A completed action does not prove that its business result happened, so add an `expect` line to check the page. See [the action outcome contract](design-agent-outcomes.md).

The loop is: open, inspect, act, verify, recover. [The agent guide](agent-browser-guide.md) gives the details and examples that its tests run.

## Who uses it

- [`deck`](https://github.com/mrwick1/deck), a self-hosted AI agent in a web app, starts `bare-mcp` for its browser tool calls.
- [`offstage`](https://github.com/mrwick1/offstage), a caged desktop for AI agents, installs `bare-mcp` and `bare-drive` from a release and gives their tools as `browser_*`.

Both use `bare` as their only browser. Each release carries `bare-mcp` and `bare-drive` for Linux amd64, Linux arm64 and Windows amd64.

## Reporting a problem

An agent that uses `bare-mcp` reports each problem it finds. In `offstage`, use `report_issue` with area `bare`. Elsewhere, file a GitHub issue on `mrwick1/bare` with the label `bare-mcp`. Give the tool call, the result and the expected result.
