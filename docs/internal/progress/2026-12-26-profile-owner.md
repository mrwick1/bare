# One owner per profile directory

Step 2 of `design-shared-profiles.md`.

## What changed

- `profile.rs`: a registry maps a profile directory to a weak `Owner`. The first `open` takes the OS lock and reads the files. Later opens in this process join the live owner. Another process still gets `OpenError::Locked`.
- The owner holds the profile, the shared store (cookies, local storage, IndexedDB, caches, permissions), the saved worker list and one saver. Pages hold an `Arc` of it. A tab keeps the owner alive after its opener closes.
- `Saver` is now a handle of a page. `Page::tick` uses `try_lock`. A busy owner gives a due time 20 ms later.
- The last holder writes the rest, closes the IndexedDB logs, then frees the lock. The registry entry goes away after the lock is free. An `open` of a dying owner waits for that, then reads the final files.
- Workers: each session keeps its own hub. Each add, update or removal goes to the list of the owner by scope. A new session starts from the list of the owner. No session writes its whole list over the list of the owner.
- Permissions are one `Arc<Mutex<Perms>>` for all sessions of the profile.
- `Action::Open` with a profile joins the live store. It does not copy from disk. A given `state` is merged into the live store. It does not replace it. This is safer for the logins of other sessions. It differs from "replace".
- The window app (`main.rs`) no longer loads the profile itself. The page joins the store.
- Profile file formats do not change.

## No write after the lock is free

- Every write to a profile file goes through the owner, under its `core` lock. `Owner::drop` flushes first and closes IndexedDB second. The OS lock is the last field, so it drops last.
- An IndexedDB log writes under the read side of `Disk.closed` (now an `RwLock`). `Disk::close` takes the write side. It waits for a running write and blocks later ones. Test: `browser_idb_log_closed_tests.rs`.
- `History` (visit log) writes by path while the shell holds the profile handle. It does not write after the handle drops.

## Lock order

- Registry lock: only in `open` (the condvar wait releases it) and in `Lock::drop`, after the other locks are released.
- `core` (writer) before the store locks (jar, local areas, perms, caches, per-origin IndexedDB store, then `Disk.closed` read side). `core` before `workers`, held briefly.
- `sync_workers` takes `workers` alone, before `core`. Never the reverse.

## Tests

- New `crates/bare/src/profile_owner_tests.rs` (9): live sharing, last handle writes, three threads with 12 rounds each lose nothing, open against last drop (200 rounds), two profiles share nothing, tab outlives its opener and is saved, busy tick gives a due time, two sessions add worker registrations and one removes its own, old-format files open.
- New `crates/bare/src/browser_idb_log_closed_tests.rs` (2).
- New `crates/mcp/tests/shared_profile_tests.rs` (7): cookie and local storage seen at once, the replaced cookie is what the other session sends (checked at the server), last change wins after the other closed, two threads lose nothing after reopen, `kill -9` after 1.5 s keeps the change, two profiles share no cookie, local storage or private cached reply, a second process is refused, a permission shows in the other session.
- Both new files ran 10 times in a row (the owner file 10, the mcp file 10). All passed.
- Old tests changed for the new API. Three lock tests in `profile_tests.rs` and `open_profile_lock_tests.rs` changed meaning: a second open in the same process now joins.
- The tab test is a unit test only. The mcp test does not drive a popup.
- Two tests in `crates/mcp/tests/server.rs` fail on the base commit too (not from this change).

## Not measured

- Cost rows. The parent should run the storage group (`cost_matrix.sh -g`) and the page-load rows. Each page tick now takes one `try_lock`.
- Not tested: a crash between the cookie file and a log write beyond what `kill -9` covers; the Windows lock.
