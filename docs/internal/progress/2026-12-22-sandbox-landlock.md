# Safety step 6a: the Landlock call

Design: [design-safety.md](../design-safety.md), part 3 (option A, chosen by the owner on 2026-12-22). Tracker: [daily-browser.md](../daily-browser.md), M4.

## Change

- New module `crates/os/src/sandbox.rs` (Linux only). `landlock(read, write)` makes a Landlock ruleset, adds one rule per path, sets `no_new_privs`, and limits the calling thread and the threads it starts later. Execution is denied everywhere. A path that does not exist is skipped. A rule on a file keeps only the file rights.
- It uses the raw system calls of the C library that `std` links. No crate is added.
- `design-safety.md` records the choice and the plan for 6b (seccomp) and 6c (the paths and the call in `main`).

Nothing calls it yet.

## Tests

`crates/os/src/sandbox_tests.rs`: a thread that limits itself reads an allowed file, gets `PermissionDenied` on another folder, writes in its write folder, and cannot write in a read folder. The test did not build before the change. `t` passes. Kernel of this machine: 7.2.15, Landlock ABI 8 (hypothesis: from the version call, value printed in the PR check).

## Cost

None until 6c. No cost row covers it.
