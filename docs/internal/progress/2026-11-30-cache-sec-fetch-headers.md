# 2026-11-30: Subresource requests use the HTTP cache again

Branch `fix/drive-cache-tests`.

## Problem

`crates/drive/tests/cache.rs` failed 3 tests on main (`the immutable script was downloaded once, left: 3, right: 1`).
`git bisect` (good `241dd7a2`, bad `3bb07cf3~1`) names `f2ceb4c6` (Send Fetch Metadata on subresource requests) as the first bad commit.

## Cause

`Plan::cacheable` in `crates/net/src/http.rs` allows the cache only when the request has no header of the caller.
`f2ceb4c6` made every subresource request carry `Sec-Fetch-Site`, `-Mode` and `-Dest`. `005e985e` added `Referer`.
So every script and stylesheet bypassed the cache.

## Change

`cacheable` ignores `Sec-Fetch-*` and `Referer`. The browser sets them and a reply does not depend on them.
Other headers (`Authorization`, `Origin`, and so on) still bypass the cache.

## Tests

- `cargo test -p bare-drive --test cache`: 3 failed before, 3 pass after.
- `t`: pass.

## Not tested

- A server that sends `Vary: Referer` or `Vary: Sec-Fetch-Site`: the cache has no variants, so it can serve one reply to both.
- Windows. The cost rows of `crates/net`.
