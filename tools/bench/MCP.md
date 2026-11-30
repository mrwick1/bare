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

Headless MCP supports a one-way callback from the initial same-origin
document of a new tab opened by `window.open(url)` or
`window.open(url, "_blank")`. Both documents must have HTTP(S) origins and
network responses without an opener-policy header or CSP sandbox. The requested and final
popup URLs must match the opener origin. Named or special targets,
`noopener` and `noreferrer` feature tokens, and links with `target="_blank"`
are outside this callback route.

The popup receives a capability with `postMessage` and `closed`.
Other properties, including `document`, raise `SecurityError`.
Callbacks use structured clone without transfer lists and enqueue a
`message` event with the sender origin and a null `source`. The destination
checks its current origin and `targetOrigin`, including for wildcard sends.
Each opening document has an inbox capped at 32 messages and 1 MiB of clone
data. A cross-document navigation or close ends the old document's endpoint.
Same-document navigations retain it. A new session with a reused name gets
a different endpoint.

The loopback probe exits with status 1 if the callback fails. The MCP
integration tests also cover document access, cross-origin isolation,
noopener, navigation, opener policy, and session-name reuse.

A separate acceptance check covers recovery after a dropped write reply.
That check needs a Deck build with the recovery fix and proof that the
server committed exactly one write through that host. The loopback
benchmark does not exercise Deck or the deployed host.
