# Three tests that failed on main

Date: 2026-12-29. No browser code changes.

- `nonblocking` (`bare-drive`): the page has an async script, and the test expects one order of the scripts. All replies came after
  500 ms, so the async script could run before the others. The reply of the async script now comes last. Machine: archMachine
  (Ryzen 9 5900HX), shared with other builds. Before: 5 of 12 runs of the file failed, and 12 of 32 runs of one test with 8 at once.
  After: 0 of 12 and 0 of 64.
- `resources`: the test expected that a `zstd` body is an error. The client reads `zstd` now. The test uses `compress`.
- `client_openssl`: a root of the peer that is not trusted is refused, as before. Its name is the name of the trusted root. The root has
  no authority key id, so the client finds the wrong signature (`BadSignature`) and not a missing issuer. The test accepts both.
