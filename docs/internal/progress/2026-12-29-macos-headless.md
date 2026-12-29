# Bare runs on macOS without a window

`bare`, `bare-drive` and `bare-mcp` built for macOS before, but no HTTPS site loaded and most text had the wrong font. Now they load public sites and
draw text as Chrome on the same Mac does. This is phase 1 of [design-macos.md](../design-macos.md), and the release part of phase 2.

- **Roots**: the certificates come from the trust settings of the Mac (user, then administrator, then system). A certificate that the user distrusts is not a root.
  `/etc/ssl/cert.pem` was the source before. It has text between the certificates, and our reader rejects that.
- **Fonts**: CoreText answers which file stands for a name or a letter, as `fontconfig` does on Linux. The generic names are those of Chrome on a Mac: Times,
  Helvetica, Menlo, San Francisco. Times, Helvetica and Courier get 15% more ascent, as in Chrome.
- **Open files**: macOS gives a process 256. The programs raise the limit to 10,240 at start.
- **Memory and CPU counters**: `bare_os::metrics` and the memory of a `bare-drive` run have values on macOS.
- **Libraries**: FFmpeg and the other optional libraries have their `.dylib` names, also in `/opt/homebrew/lib`.
- **Tools**: `tools/mac.sh` runs a command on the Mac in a copy of the worktree. `tools/release-local.sh` builds `bare-mcp-darwin-arm64` and
  `bare-drive-darwin-arm64` there and runs the offstage gate there. `--skip-macos` leaves them out when the Mac sleeps.

Security, CoreFoundation and CoreText open at their first use, so a page with no such need does not load them.

## Results

Mac: MacBook Pro, M1 Pro, macOS 27.2, on battery. One load for each site.

| | main | now |
|---|---|---|
| Public sites that load (10 tried) | 0 | 9 |
| Roots read | an error | 150 |
| `TestBareBrowser` of offstage | failed at its report check | passed |
| Failing test targets of the crates `os`, `net`, `window`, `tls`, `media`, `rtc`, `mcp` | 13 | 2 |

The tenth site, Stack Overflow, answers 403 to Bare on Linux too. BBC loads in `bare-mcp`, but `bare --run` did not end in 30 s. A page with 9 writing systems and
emoji has its lines at the same places as Chrome 155 on the same Mac. The input field is 5 px wider, and the pixels of the letters are not compared.

Two targets of `bare-mcp` fail. `tool_total_size_tests`: the tool texts have 24,664 characters and the limit is 24,500. It fails on Linux too.
`open_webrtc_tests`: its helper `tests/host_common/mod.rs` needs `XDG_RUNTIME_DIR`, which a Mac does not have. The same helper stops
`cargo check --all-targets` for Windows, also before this change. The fix is two lines (`#[cfg(unix)]` and `unwrap_or_default()`), and both pass with it.
It is not in this change, because `t` runs a changed `mod.rs` of `tests/` as a test target and fails.
1,303 tests passed in the full run on the Mac. The 14 other failing targets of that run were fixed or marked as Linux only, and passed when they ran again, with that fix in place.
The shared host of `bare-mcp` is Linux only, so its tests are too.

Linux cost: archMachine, `bare-mcp` opens a local page with 9 texts and takes a screenshot, instructions of the user part, first run (cold) left out, 3 runs each.
Base f2b9b2259: 150.4 to 150.7 M. Now: 150.6 to 150.8 M (+0.1%). The pixels are the same.

## Limits

- PingFang has an outline format that we cannot read (`hvgl`). Its letters come from another font of the Mac.
- `cpu_ms` of a step is 0 on macOS, as on Windows.
- `bare --window` has no window on macOS (phase 3). Dark mode moved there, because only a window asks for it.

## Not tested

A Mac with Intel, another macOS version, a certificate that a company added, a distrusted certificate, and the tests of the crates that are not in the table
(`bare`, `layout`, `css`, `vex`).
