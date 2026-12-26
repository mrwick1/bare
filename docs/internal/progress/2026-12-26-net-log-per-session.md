# The network log belongs to its session

Step 1 of `design-shared-profiles.md`.

## What changed

- `trace::Log` is a list of request records. A `Client` can hold one (`use_log`). Its forks share it.
- `trace::begin` takes the log of the client. The record keeps it (`Rec::sink`). `trace::push` writes to it. All five `push` sites stay as they were.
- A client with no log writes to the process-wide list. `BARE_NET_TRACE` and `dump` work as before.
- `Session::with_client` gives each session its own log. It no longer drains the process-wide list. The two `take` calls of a session read its own log.
- A worker thread is shared by all forks. A job now sets the log of the client that spawned it (`parallel.rs`). Without this, a request of session B was written to the log of session A, the first user of the worker. The test showed it.
- A tab (`NAME~2`) is a `Session::new`, so it has its own log.

## Tests

- New: `crates/mcp/tests/network_log_sessions_tests.rs`. Session A and session B run in one server. B makes a request from a timer. After it ends, A runs a step. Only B lists the request.
- It failed on the old code (A listed `/b/only-b`) and passes now.
- There is no local HTTP/2 test server in the repo (HTTP/2 needs TLS). The HTTP/2 path is not tested. It uses the same record and the same `sink`: the record is made in `attempt_net` with the log of the client, and `h2::Body::drop` pushes it.

## Not measured

- Cost rows. The parent should run the `cost_rows.txt` rows of the network group (`cost_matrix.sh -g`). The change adds one `Option<Arc>` clone per request while tracing is on, and nothing while it is off.
- Marks (`trace::mark`) and the page wait stay process-wide. They are debug data for `BARE_NET_TRACE`.
