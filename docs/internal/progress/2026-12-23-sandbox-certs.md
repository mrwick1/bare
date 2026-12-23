# Sandbox: follow the trust store link (2026-12-23)

## Problem

On openSUSE Tumbleweed (arjun-e16), every HTTPS page in the window failed with "network error: protocol". `/etc/ssl/ca-bundle.pem` is a link to `/var/lib/ca-certificates/ca-bundle.pem`. Landlock allowed `/etc` but not `/var`. The trust store loads at the first TLS connection, after the sandbox is on. With `BARE_NO_SANDBOX=1` the pages loaded.

## Change

- `sandbox::LINKS`: the files whose real paths the sandbox allows. It adds the four trust store paths of `bare_os::trust::UNIX_PEM_PATHS` to `resolv.conf`, `hosts` and `localtime`.
- Test: `sandbox_links_tests.rs` (fails before the change).

## Check

arjun-e16, offstage screen, sandbox on, new profile:

- `https://google.com`: the page loads (before: "network error: protocol").
- Address bar search goes to DuckDuckGo. Ctrl+T, the + button, a click on a tab and Ctrl+W work.

## Cost

No cost rows: the change runs once at the start of the window.

## Not tested

- Other distributions with trust store links outside `/etc`, `/usr` and the listed paths.
