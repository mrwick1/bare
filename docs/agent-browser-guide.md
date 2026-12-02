# Agent browser guide

This guide shows how an agent drives `bare-mcp`. Each example uses tools and arguments that exist on this base. `crates/mcp/tests/agent_guidance.rs` runs them against `tools/fixtures/agent-guide/index.html` (loopback, synthetic data).

## The loop

1. **Open.** `open {"url": "http://127.0.0.1:8080/"}` starts the live session `main`. Add `"snapshot": true` to get the outline in the same reply.
2. **Inspect.** `snapshot` gives the outline with refs (`[e3] button "Accept notice"`). `find {"role": "button", "name": "Accept notice"}` gives only the matches.
3. **Act.** `act {"op": "click", "ref": "e3"}`, or use a semantic locator: `act {"op": "type", "loc": "label=\"Nickname\"", "text": "Ada"}`.
4. **Verify.** A receipt that says `ok` says the input was delivered. It does not say the business result happened. Check the page: `step {"steps": "expect text=\"Saved Ada\" visible"}`, `read`, `links`, or `screenshot` for visual evidence.
5. **Recover.** On a failure, read the error and its hint, then `snapshot` or `read`. Retry a side effect (a submit, a purchase) only after the page shows it did not happen.

Use `read` for the text of the page or of one element (`ref`), and `links` for URLs (filter with `text`, `root`, `external`). Use `screenshot` only when text does not explain the page. Use `eval` to read a value. Do not use it to click or type: it skips the user input path.

## Sessions and saved state

- A **live session** is a running page. The name is `session` (default `main`). Sessions run side by side: `open {"url": ..., "session": "other"}`. A new `open` of the same name ends the old page. `close {"session": "other"}` ends one. `sessions` lists them.
- A **saved login** is a name for cookies and storage. `save_state {"name": "shop"}` stores it in memory (add `file` to also write a private file that holds live credentials). `open {"url": ..., "state": "shop"}` starts a new live session from it. Memory ends with the server.
- A **profile** keeps the cookies and `localStorage` on disk between server runs. `open` uses the profile `default`, or `"profile": "NAME"` (a name or a path). When another process holds `default`, the session is in memory and the receipt says so. A `state` wins for its open; the page then saves to the profile.
- A public page needs only `open`. Use `ensure_session` for an authenticated journey: it restores the saved name and runs `check`. With no saved session, it runs `login`, checks the result, and saves the session. The page stays open for `step`.
- Set `expired` to confirm expiry before logging in again after a failed restored check. For example, use `expect role=button name="Sign in" visible` if that button marks an expired session. Use literal assertions on an element, URL, title or cookie. All assertions must pass. If any fails, the tool returns the original check failure and leaves the restored page open. Omit `expired` to retry login on any failed restored check report.
- `open` shares the HTTP cache with earlier opens. Add `"fresh": true` for a clean network client.

## Traps

| Situation | What happens | What to do |
|---|---|---|
| Ref lifetime | Refs stay valid until the page navigates. | `snapshot` or `find` again after a navigation. |
| Duplicate target | `FAILED duplicate: ... matches 2 elements`, with the hint to use a ref. | Take the ref from `find`, narrow the locator, or add `nth=N` (from 0) to pick one match: `css="a.item" nth=1`. With exactly one rendered match, no `nth` is needed. A step syntax error (for example a quote inside an unquoted value) is `invalid_arguments`: fix the locator. |
| Overlay | `FAILED covered: input#a is covered by div ...`. | Close the overlay first (its button, or `press` Escape), then repeat the act. |
| Delayed result | The page changes after the receipt. | `step` with `expect ...`. It waits until its time limit. |
| Field text | `act type` clears the field, then types. `\n` is Enter. | Do not clear it yourself. |
| Submit | `press` Enter with `ref` or `loc` in a form field submits the form. | Verify the result, not the key press. |
| select / check / upload | `select` takes a label or value (`options` for a multiple select). `check` clicks only when the state differs. `upload` takes `files`. | Verify with `expect LOC checked` or `expect LOC value~"..."`. |
| Dialogs | A dialog that `act` opens is accepted by default. Use `"dialog": "dismiss"` to cancel. The receipt lists each one. | Check the receipt. A dialog from a timer is always dismissed and is listed on the next reply. |
| New tab | `opened tab: main~2 URL`. It is a new session. | Use `session: "main~2"`, then `close` it. |
| Downloads | A download does not replace the page. The receipt names the file. | `downloads` lists them. |
| Secrets | Put credentials in `secrets_file` (`NAME=value`) and use `${NAME}` in step lines. Known secrets show as `[secret]`, and `screenshot` is refused while one shows. | Never put a credential in a step text, file or report. |
| Long output | `snapshot` keeps 12000 characters by default and says what it cut. `read` returns pages of 8000. | Use `offset`, `root`, `max_chars`, or `find`. |
| Time limit | `act` waits as long as the `timeout_ms` that `open` set. `act` takes no `timeout_ms`. | Set `timeout_ms` on `open` (or `timeout MS` in `step`). |

## Examples that run

### Open, find, act, read

```json
{"tool": "open", "arguments": {"url": "http://127.0.0.1:PORT/", "snapshot": true}}
{"tool": "find", "arguments": {"role": "button", "name": "Accept notice"}}
{"tool": "act", "arguments": {"op": "click", "ref": "e3"}}
{"tool": "read", "arguments": {}}
```

Evidence: the notice text is gone from `read`. Tests: `open_find_act_read_and_an_overlay_is_closed_before_the_page_is_used`.

### Fill a form and verify

```json
{"tool": "act", "arguments": {"op": "type", "loc": "label=\"Nickname\"", "text": "Ada"}}
{"tool": "act", "arguments": {"op": "select", "loc": "label=\"Colour\"", "text": "Blue"}}
{"tool": "act", "arguments": {"op": "check", "loc": "label=\"Terms\""}}
{"tool": "act", "arguments": {"op": "press", "loc": "label=\"Nickname\"", "key": "Enter"}}
{"tool": "step", "arguments": {"steps": "expect label=\"Nickname\" value~\"Ada\"\nexpect label=\"Terms\" checked\nexpect text=\"Saved Ada\" visible"}}
```

Evidence: `step` returns `"ok": true`. Test: `a_form_is_filled_and_the_result_is_verified_with_step_expect`.

### Delayed data

```json
{"tool": "act", "arguments": {"op": "click", "loc": "role=button name=\"Load report\""}}
{"tool": "step", "arguments": {"steps": "expect text=\"Report ready: 3 rows\" visible"}}
```

A failed `expect` leaves the session open. Test: `a_delayed_result_is_awaited_with_expect`.

### Overlay and duplicate recovery

`act {"op": "check", "loc": "label=\"Terms\""}` fails with `covered` while the notice shows. Close the notice by ref, then repeat. Test: `a_covered_target_and_a_duplicate_locator_are_errors_with_a_hint`.

### A second session

```json
{"tool": "open", "arguments": {"url": "http://127.0.0.1:PORT/?second", "session": "other"}}
{"tool": "read", "arguments": {"session": "other"}}
{"tool": "close", "arguments": {"session": "other"}}
```

Test: `a_named_second_session_runs_beside_main`. `the_tools_and_arguments_of_the_guide_exist` checks the tool and argument names of this guide against `tools/list`.

## When bare is wrong

If a step fails and the page looks fine in a real browser, call `diagnose`. It gives a verdict: site problem, bare gap, network or unclear. Report a bare gap by the route that your host gives (offstage: `report_issue`, area `bare`; else a GitHub issue on `mrwick1/bare` with the label `bare-mcp`). Give the tool call, the result and the expected result.

## Scoped discovery

Pass `scope` to search within one container. For example, use
`find {"role":"button","name":"Save","scope":{"role":"form","name":"Billing"}}`.
The scope name matches the entire accessible name, with whitespace collapsed
and case preserved. The supported roles are `row`, `form`, `dialog` and
`region`. You can also use a live ref with `"scope":{"ref":"e7"}`.
Scope filters candidates before ranking and works with a CSS filter.

If several rendered containers match, `failure.code` is `ambiguous_scope`.
Inspect up to five refs from `failure.scope_refs` with `read`, then pass one
as the scope. Refresh the observation if the scope ref is stale or detached.

## Action outcomes

`act` returns `action_status`, `page_status` and `verification` in
`structuredContent` and in a second text block. A completed action does not
prove that its business result succeeded. An unknown action status does not
prove that a retry is safe.

Pass `expect` with one or more driver assertion lines to check the result.
Checks are validated before dispatch. JavaScript assertions and action steps
are rejected. A failed postcondition keeps `action_status: completed`.
The `step` examples above remain valid.

When the action produces a full-page observation, `page_changes` names its
document and revision and summarizes changes since the baseline. Each ref
list holds up to 20 entries. Counts can include outline rows without refs
and changes beyond the receipt's text budget. After a reset, the summary
names the reset reason and starts a fresh baseline. Use the text receipt
for names, values and changed text. `snapshot: false` omits the summary.

An uncertain outcome can include `next_action`. After a failed postcondition,
`inspect_page` directs the agent to inspect the result before deciding whether
to act again.

## Observation identity and recovery

Snapshots identify the document and observation revision (`doc: dN rev M`). Revisions count full-page observations. They do not prove that the page stayed unchanged between calls. Refs belong to one document of one session. Refresh them after navigation, and never pass a ref to another session.

Diffs list removed controls. Truncated rows, pending removals and supplemental text remain available on a later diff. A root-scoped snapshot preserves the full-page baseline. A mode or document change produces a labelled reset.

A failed tool call includes `structuredContent.failure` with `code`, redacted `message`, `next_action` and `input_dispatched`. On `act`, this object accompanies the execution and verification states. A failed postcondition can therefore report both `action_status: completed` and a recovery suggestion. It does not authorize repeating the action. Failed `step` reports retain their report semantics and include the same failure evidence.

## Concurrent sessions and cancellation

Calls in one session run in arrival order. Independent sessions and control requests can progress while another session waits. Replies can arrive out of order across sessions; match them by JSON-RPC request id.

A client can send `notifications/cancelled` with `params.requestId`. The cancelled request gets no reply. Cancellation is cooperative: it is checked between attempts and at driver wait points. It does not interrupt arbitrary scripts, native blocking reads, or work already sent to the page. Inspect the page before a side-effect retry. Closing input cancels outstanding work and reaps owned suite workers.

## Task evaluation

[Browser task evaluation](internal/agent-evaluation.md) supplies eight seeded local tasks, transcript collection and independent graders. Scripted smoke runs test the protocol and fixtures. They are not evidence of real-agent success.

## Rank ambiguous targets

Use `find` with a locator and an optional `query`. For example, pass
`{"role":"button","name":"Edit","query":"Edit invoice 1042"}`.
Bare ranks the matches by role, name and nearby row, list item, group, region
or form text. It shows up to five candidates. Check the context and choose
a ref. A call without `query` uses the normal locator order and result limit.

To collect feedback, start `bare-mcp` with `BARE_RANK_FEEDBACK` set to a local
JSONL file. An `act` on a ranked ref records feedback after its `expect` passes.
If the correct choice replaces an explicitly rejected ref, pass that ref as
`corrects`. Both refs must come from the latest ranked search. The file contains
three numeric features for each labeled candidate. It does not contain refs,
queries, page text or URLs. Train on explicit correction pairs.

Run `python3 tools/train-element-ranker.py feedback.jsonl held-out.jsonl model.json`.
Use a separate set of sites for the held-out file. Each JSONL record has this
shape:

```json
{"query":"Edit invoice 1042","expected":1,"candidates":[{"text":"Edit in Invoice 1041","features":[0,0.3333,0.6667]},{"text":"Edit in Invoice 1042","features":[0,0.3333,1]}]}
```

Keep the fixture candidates in normal locator order. The script compares
first-match selection, default weights, and trained weights. Set
`BARE_RANK_MODEL` to the candidate model file only after reviewing the results.
Use synthetic or sanitized text for fixtures.

To evaluate a local LLM, add `--llm-command 'COMMAND ARGUMENTS'`. The command
reads one JSON object with a query and a list of candidate strings on stdin.
It returns one zero-based candidate index as JSON on stdout. The script counts
errors and timeouts as misses and reports latency. Live browser calls use the
linear ranker.
