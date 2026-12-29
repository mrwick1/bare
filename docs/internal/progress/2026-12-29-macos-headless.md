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

