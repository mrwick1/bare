# Loopback MCP checks

Build Bare at a recorded commit. Copy the binary to a fixed path before the run.

```sh
cargo build --locked --release -p bare-mcp
python3 tools/bench/mcp_journeys.py /path/to/bare-mcp /path/to/new-results --browser-sha "$BASE"
python3 tools/bench/ranking/find_cases.py /path/to/bare-mcp tools/bench/ranking/held-out.jsonl
python3 tools/bench/mcp_popup.py /path/to/bare-mcp
```

The benchmark runs three fresh processes per session count. Each process runs
20 delayed report journeys per named session. Named sessions start each
journey together and each session gets its own server and fixture state.
The task grader verifies that the server accepted the exact note once. The
wait must also succeed. Each journey uses one open, one find, four act calls
and one close. RTT starts immediately before calling the stdio client and
ends immediately after the reply arrives at the caller. It includes JSON
encoding, transcript overhead, dispatch, the tool itself and decode. Compute
p95 by nearest rank over all replies for that tool within each repetition,
including error replies. Count missing replies as failures and exclude them
from the RTT percentile. Count every attempted call for calls per success.
Read the process VmHWM before shutdown. This is the peak for the MCP process
and all of its threads. Fixture servers and the Python client run outside
that process. Scripted stdio runs have no provider token usage.

## Popup compatibility

The probe exits with status 1 when the same-origin callback fails. The
current blocker is one controlled journey, popup sign-in that depends on an
opener message. The probe checks tab readiness, a wrong target origin, a
cross-origin document read and reuse of the opener session name after close.
With an absent opener, the negative checks are controls only. Repeat them
with an active opener before accepting a fix.

`bare::agent::Event::Tab` carries the URL. MCP uses it to start a separate
session on another thread. It copies opener storage and cookies but has no
link back to the opener. The existing remote-window message route targets
frames within a browsing context. Adding a new route affects the browser,
agent events, the driver and MCP session lifecycle.

For the callback pilot, carry opener eligibility with the tab request and
bind the endpoint to the originating browsing context using a stable
identity for its lifetime. Honor explicit and implicit noopener rules and
opener policy before exposing the endpoint. Reuse the engine's scoped
message serialization and bounded queues. Capture sender origin when a
message is posted. Validate the destination origin at delivery. Revoke the
link when either endpoint closes or when browser policy severs it. Require
the bridge to pass a successful callback as well as wrong target origin,
cross-origin document, noopener, navigation and close/reopen checks.

A separate acceptance check covers recovery after a dropped write reply.
That check needs a Deck build with the recovery fix and proof that the
server committed exactly one write through that host. The loopback
benchmark does not exercise Deck or the deployed host.
