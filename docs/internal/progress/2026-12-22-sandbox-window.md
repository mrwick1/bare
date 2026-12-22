# Safety step 6c: the sandbox in the window

Design: [design-safety.md](../design-safety.md), part 3, option A. Tracker: [daily-browser.md](../daily-browser.md), M4.

## Change

`bare::sandbox` (Linux) gives the paths of the window sandbox and enters it:

- Read only: `/usr`, `/etc`, `/lib`, `/lib64`, `/proc`, `/sys`, `/dev`, `XDG_RUNTIME_DIR`, the real targets of `/etc/resolv.conf`, `/etc/hosts` and `/etc/localtime`, and `Documents`, `Pictures`, `Desktop`, `Videos` and `Music` in the home folder.
- Read and write: `/tmp`, `/dev/shm`, the data, cache and profile folders, and the download folder (`XDG_DOWNLOAD_DIR` or `~/Downloads`).
- All other paths are closed. This includes the home folder itself and its hidden folders (`.ssh`, `.gnupg`, `.config`).

`enter` makes the data, cache and profile folders first. Landlock cannot add a rule for a missing folder, and the sandboxed process cannot make it later. Then it calls `landlock` and `seccomp(true)`.

`main` calls `enter` in `--window` mode, before the page thread starts. `BARE_NO_SANDBOX=1` turns it off. An error prints `bare: <error>; the window runs without a sandbox`, and the window runs.

Limits: the file picker of the portal gives a path. A file outside the user folders above cannot be uploaded. Headless and MCP modes have no sandbox.

## Tests

- `sandbox_paths_tests.rs`: the home folder, `.ssh`, `.gnupg`, `.config` and `/root` are closed; the profile, the CRL cache, the downloads and the user folders are open; the real target of `/etc/resolv.conf` is open.
- `sandbox_dirs_tests.rs`: `make_dirs` makes the data, cache and profile folders. It did not build before the fix.

`t` passes.

## Real-window check (offstage screen, 2026-12-22)

Machine: archMachine, kernel 7.2.15, Landlock ABI 10. A release build with `HOME`, `BARE_DATA_DIR` and `BARE_CACHE_DIR` in a test folder and `BARE_FILE_ROOT=/`.

| Case | Result |
| --- | --- |
| `https://example.com/` | Loads. The first try failed with `network error: dns`; fixed by the real target of `/etc/resolv.conf` |
| `file:///…/sbx/secret.html` (outside the sandbox) | "This page did not load / the file cannot be opened" |
| `file:///…/sbx/home/Documents/ok.html` | Loads: "allowed: Documents page" |
| Same `secret.html` with `BARE_NO_SANDBOX=1` | Loads: "secret: outside the sandbox" |
| `https://letsencrypt.org/` with no cache folder | The cache folder, `cache/http` and 5 CRL files are written. Before the fix, no cache folder was made |
| `/proc/<pid>/status` | `NoNewPrivs: 1`, `Seccomp: 2` |
| Session restore | The saved tabs come back under the sandbox |

RSS after `letsencrypt.org` with 7 restored tabs: 70,008 kB (one run). The sandbox adds no heap. Hypothesis: the change in idle RSS is under the noise; no A/B run was made.

## Cost

`enter` runs once per window start: a few `open` and `landlock_add_rule` calls and one filter load. No cost row covers `main` or the sandbox.

## Bug found

"Ctrl+L then Ctrl+V appends the paste to the old URL instead of replacing it" (filed).
