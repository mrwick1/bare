# Design: Bare and offstage on macOS

Status: the owner accepted phases 1 and 2 on 2026-12-29. Phases 3 and 4 are proposals.
Base: bare `b8865c98`, offstage `09e25fc`. Test machine: MacBook Pro, M1 Pro, macOS 27.2.
This document does not change code.

## Goal

A Mac user installs the offstage plugin. The agent then gets the `browser_*` tools, as on Windows. Later, `bare --window` opens a real Mac window.

## What works today

We built and ran unchanged `main` on the MacBook.

- The release build of `bare`, `bare-drive` and `bare-mcp` passes in 2 min 53 s. The binaries need only system libraries.
- A local page loads, runs and paints.
- With a trial patch that skips the text in the certificate file, example.com, Wikipedia, Hacker News and GitHub load and settle (one run each). Peak memory was 5 to 78 MB. The patch is not in the repository.
- offstage compiles for `darwin/arm64`. Its real-Bare test (`TestBareBrowser`) passes the browser steps before its report check. It fails there because reports refuse macOS.
- Of the `bare-os`, `net`, `window`, `tls`, `media`, `rtc` and `mcp` tests, 13 test targets fail. We read the cause of three (below). The other ten are not examined.

## What is broken

| Gap | Evidence | Fix |
| --- | --- | --- |
| No HTTPS site loads | `/etc/ssl/cert.pem` has text between the certificates. `decode_pem` rejects it. | Read the roots from the macOS trust store (Security framework), as `decisions.md` asks. This also gives the roots that the user or the company added, and obeys a distrust setting. |
| Few open files | The soft limit is 256. DNS tests fail with `TooManyOpenFiles`. | Raise the soft limit at start with `setrlimit`. |
| No system fonts | `fontconfig` is absent. Chinese, Japanese, Korean and emoji are blank. Arial becomes Noto Sans. | A CoreText backend for the four questions of `fontconfig.rs`: `find`, `for_char`, `by_name`, `sources`. |
| No window | Done: `crates/window/src/cocoa.rs`. | |
| No memory or CPU numbers | `metrics::snapshot` is empty. | `task_info` and `getrusage`. |
| No dark mode | Done: `scheme.rs` reads `AppleInterfaceStyle`. | |
| No video or audio | `dl.rs` is Linux only, and names are `.so`. | Open the `.dylib` names. Homebrew FFmpeg 9 on this Mac has the right major version (63). |
| offstage file locks fail | `flock_other.go`: "file locks need Linux". | Use `flock`, which macOS has. |
| offstage cannot install | `install.sh` stops on Darwin. It uses `sha256sum`, `flock`, `mapfile` and `mv -T`. The Mac has Bash 3.2. `update.go` and `report.go` refuse macOS. | A Mac path in the installer, the launcher and the updater. |
| The macOS check does not run | `portable_check.sh` stops at `ring`: no Apple headers on Linux. | Run this check on the Mac over SSH. |

## Phases

Each phase is useful alone. Each item is one small PR.

### Phase 1: headless Bare on the Mac

1. Trust roots, open file limit, metrics and dark mode, in `bare-os`.
2. CoreText fonts.
3. Triage of all failing tests. Fix real faults. Mark Linux-only tests.
4. `portable_check.sh` builds and tests on the Mac over SSH.

Done when 10 public sites load on the Mac, and `TestBareBrowser` passes there.

### Phase 2: the plugin and its MCP server

1. Bare release: add `bare-mcp-darwin-arm64` and `bare-drive-darwin-arm64`, built on the MacBook over SSH.
2. offstage: file locks, process groups, reports and paths for macOS.
3. offstage release: `offstage-darwin-arm64`, the manifest, `install.sh`, the plugin launcher and the updater.
4. `docs/beta-macos.md`.

Done when a clean Mac account installs the plugin from Claude Code and an agent completes a journey on a live site.
The tools are the `browser_*` set, `report_issue` and `browser_save_test`.

### Phase 3: the Mac window

1. `crates/window/src/cocoa.rs`, with the same `Window` and `Waker` as `wayland.rs`. It keeps the rules of `redraw.rs` and `slots.rs`.
2. Pixels go to a `CALayer` through an `IOSurface`, so no copy is made. Retina scale comes from `backingScaleFactor`.
3. Keyboard, pointer, scroll, cursor, clipboard and title. Command takes the place of Control for copy, paste and the browser shortcuts.
4. The file dialog (`NSOpenPanel`).
5. A `Bare.app` bundle.

Items 1 to 3 are done (`progress/2026-12-30-mac-window.md`). Items 4 and 5 are open.

Done when a person can browse, type, copy and paste, and resize on the MacBook, and an idle window uses no CPU.

### Phase 4: performance

Run the public journeys on the Mac, 3 times each: instructions, peak memory and time to ready. The Mac has 16 KB pages, so memory can differ.
Compare the system allocator with jemalloc before a choice. Write the numbers in `progress/`.

## Options

| Choice | Selected | Other | Reason |
| --- | --- | --- | --- |
| Trust roots | macOS trust store | Skip the text in `cert.pem` | The file lacks the roots that a user or company adds. |
| Fonts | CoreText | Homebrew `fontconfig` | A user must not install a package. Chrome on a Mac uses CoreText. |
| Window | Cocoa through `objc_msgSend` | `winit` | `decisions.md` already chose it. It adds no dependency. |
| Release build | On the MacBook over SSH | Cross-build on Linux with Apple headers | It is a 3-minute build with no extra tool. The Apple SDK license limits use on other hardware (to verify). |
| CPU | Apple silicon only | Also Intel | We have no Intel Mac to test. |

## Limits

- No hidden screens for native Mac apps. macOS has no public API for a private second display (to verify). This needs its own design.
- Camera capture and screen recording are not in this plan.
- Releases need the MacBook awake. If it sleeps, `--skip-macos` publishes the other systems, and Mac users keep their version.
- The binaries are ad-hoc signed. A `curl` install sets no quarantine flag, so it should run (to verify on a clean account). An app that people download in a web browser needs a paid Apple Developer account and notarization.
