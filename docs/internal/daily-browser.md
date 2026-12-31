# Daily browser: tracker

Goal (owner, 2026-12-22): make Bare a lean daily browser for the owner and a few friends, on Linux and Wayland. Keep it fast and light. No extensions, sync, password manager, PDF viewer or GPU renderer.

Each milestone is done only when its check passes. The check output goes in the milestone entry.

| Milestone               | Scope                                                                                                           | Check                                                                           | Status      |
| ----------------------- | --------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------- | ----------- |
| M1 HiDPI                | Sharp text at scale 2 and 1.5 (`wp_fractional_scale_v1`)                                                        | A screenshot at each scale; the glyph edges are not blurred                     | Done        |
| M2 Minimal chrome       | Address bar (URL or search), tab strip, back, forward, reload, loading bar, mouse. Vim keys stay                | Open 5 sites with the mouse only                                                | Done        |
| M3 Profile              | History with search, bookmarks, tab restore after a restart or a crash, file upload picker (XDG portal)         | `kill -9`, restart: the tabs come back                                          | Done        |
| M4 Safety               | HSTS with the preload list, certificate revocation checks, seccomp and Landlock sandbox around the page process | The HSTS and revoked badssl.com pages fail; the sandbox blocks a test file read | Done        |
| M5 Audio and video      | H.264, VP9 and AV1 with AAC and Opus, MSE, audio through PipeWire                                               | A YouTube video plays 60 s with sound; seek works. CPU and RSS against Chrome   | In progress |
| M6 Ad and tracker block | EasyList-style rules                                                                                            | Fewer requests and lower RSS on 5 news sites                                    | Not started |
| M7 Ship                 | AppImage and AUR package, update check, crash report file                                                       | Install on a clean user account, then do the M2 check                           | Not started |

## M1 HiDPI

Design: [design-hidpi.md](design-hidpi.md).

Steps:

1. Design and tracker (this file).
2. Paint: draw the display list at a device scale.
3. Window: `wp_fractional_scale_v1` and `wp_viewporter`; the shell and the page take the scale.
4. `devicePixelRatio` and the `resolution` media feature follow the scale.

Open bugs: none yet.

Done: step 1 (#1329), step 2 (#1330), step 3 (#1331), step 4 (#1332).

Check (nested Hyprland 0.57.2, `grim`): the share of blurred ink pixels in the text fell from 0.969 to 0.516 at scale 1.5, and from 0.960 to 0.431 at scale 2. See [2026-12-22-hidpi-window.md](progress/2026-12-22-hidpi-window.md). A page in the real window reads `dpr=2 2dppx=true` at scale 2 and `dpr=1.5 2dppx=false` at scale 1.5. See [2026-12-22-hidpi-dpr.md](progress/2026-12-22-hidpi-dpr.md).

Known limits: the first script of a page reads `devicePixelRatio` 1 when it runs before the compositor sends the scale. The scroll bar arrows and thumb use fixed pixel sizes. A scale change while the window is open is not tested.

## M2 Minimal chrome

Design: [design-chrome.md](design-chrome.md), replaced by [design-no-bars.md](design-no-bars.md) on 2026-12-30.

Steps:

1. Design (this PR).
2. Band: the page draws below the chrome; the tab row, the tool row and the loading bar.
3. Mouse on the chrome: tabs, close, new page, back, forward, reload.
4. Address bar editing and the common keys (Ctrl+L, Ctrl+T, Ctrl+W, Ctrl+Tab, F5).
5. Real-window check: 5 sites with the mouse only.

Done: step 1 (#1333), step 2 (#1334), step 3 (#1335), step 4 (#1336), step 5 (#1337).

Check (offstage screen, mouse only, the keyboard typed only URL text): example.com, wikipedia.org (then a link and back), news.ycombinator.com in a new tab, github.com, a search, then rust-lang.org from a search result; a tab closed with its cross. See [2026-12-22-chrome-check.md](progress/2026-12-22-chrome-check.md). Idle RSS on example.com: 20,324 kB with the band, 20,428 kB without (median of 3).

Open bugs (Bare, filed with `report_issue`): Hacker News titles are centered (quirks-mode table `text-align`); the github.com hero is empty.

Known limits: back and forward are not grey when there is no history; no hand cursor over the band.

## M3 Profile

Design: [design-profile-daily.md](design-profile-daily.md).

Steps:

1. Design (this PR).
2. Session restore with lazy tabs; `bare --window` with no URL.
3. The history log and its index.
4. Suggestions in the address bar.
5. Bookmarks: the file, Ctrl+D, the star.
6. A small D-Bus client and the portal call in `bare-os`.
7. A click on a file input opens the portal.
8. Real-window check.

Done: step 1 (#1338), step 2 (#1340), step 3 (#1341), step 4 (#1342), step 5 (#1343), step 6 (#1344), step 7 and step 8 (this PR).

Check, tab restore (offstage screen): 3 tabs opened with the mouse, the second one current, `kill -9`, then `bare --window` with no URL. The same 3 tabs came back with the second one current; the tab strip was pixel-identical. A click on a restored tab loaded it. See [2026-12-22-session-restore.md](progress/2026-12-22-session-restore.md).

Check, history and bookmarks (nested Hyprland): typed text listed the matching pages, Down and Enter opened one, and a bookmark ranked above a page with more visits after a restart. See [2026-12-22-history-suggest.md](progress/2026-12-22-history-suggest.md) and [2026-12-22-bookmarks.md](progress/2026-12-22-bookmarks.md).

Check, file picker (offstage screen, a private session bus with `xdg-desktop-portal` and the GTK backend): a click on a file input opened the GTK dialog, and the chosen file reached the page (`chosen: pickme.txt 22 bytes`). See [2026-12-22-file-input.md](progress/2026-12-22-file-input.md).

Open bugs: a file input draws as an empty box, with no button and no file name (filed).

Next step: M5.

## M4 Safety

Design: [design-safety.md](design-safety.md).

Steps:

1. Design (this PR).
2. Dynamic HSTS: the header, the profile file, the upgrade in navigation, fetches and redirects.
3. The preload table and its build script.
4. CRL parse and signature check in `bare-tls`.
5. The CRL cache and the fetch, connected to verification.
6. The sandbox, after the owner's choice between a sandbox of the whole process and a page process.
7. Real-window check.

Facts (2026-12-22): `revoked.badssl.com` has no OCSP URL, only a CRL (148,740 bytes, 3,287 serials). The Chromium preload list has 98,069 entries.

Done: step 1 (#1346), step 2 (#1347 in memory, #1348 the profile file), step 3 (#1350), step 4 (#1351), step 5 (#1352 fetch and memory cache, #1353 the disk store). Fix: the sandbox follows the trust store link out of `/etc` (openSUSE), so HTTPS loads there (this PR).

Real-window check, part 1 (nested Hyprland, 2026-12-22):

- HSTS: a window opened `https://hsts.badssl.com/`. The next window opened `http://hsts.badssl.com/`, was upgraded to `https://` and showed "HSTS is working." This needed the fix #1354: the first page of a window did not have the saved hosts.
- Revocation: `https://revoked.badssl.com/` shows "This page did not load / network error: the certificate is revoked". Before this PR the window was blank (bug filed: "A failed page load in the window shows a blank page with no reason").
- Sandbox: see part 2.

The owner chose sandbox A, the whole process (2026-12-22). Step 6a: the Landlock call (#1356). Step 6b: seccomp (#1357). Step 6c: the call in `main` (this PR).

Real-window check, part 2 (offstage screen, 2026-12-22): `file:///…/secret.html` outside the sandbox shows "This page did not load / the file cannot be opened". A file in `~/Documents` loads. With `BARE_NO_SANDBOX=1` the same secret file loads. `NoNewPrivs: 1`, `Seccomp: 2`. The CRL and HTTP caches are written under the sandbox. Detail: [progress/2026-12-22-sandbox-window.md](progress/2026-12-22-sandbox-window.md).

M4 is done. Limits: the sandbox covers the whole process, not a page process (owner's choice). Uploads work only from `Documents`, `Pictures`, `Desktop`, `Videos`, `Music` and the download folder.

Bug "Ctrl+L then Ctrl+V appends the paste to the old URL instead of replacing it": fixed in [progress/2026-12-22-address-paste.md](progress/2026-12-22-address-paste.md).

Next step: M5.

## M5 Audio and video

Design: [design-media.md](design-media.md). The owner chose the FFmpeg of the system, loaded at run time (2026-12-22).

Done: step 1, the design (#1361). Step 2, video decode in `bare-media` (#1362). Step 3, audio decode and output (#1363). Step 4, the fMP4 parser (#1364). Step 5, the WebM parser (#1366). Step 10, part 1: `CDATASection` and `ProcessingInstruction` for YouTube's Shady DOM polyfill (#1367). Step 6a, `MediaSource`: the object, `isTypeSupported`, the object URL and the attachment to a media element (#1369). Step 6b, part 1: the `SourceBuffer` model in `bare-media` (#1373). Step 6b, part 2: the JavaScript `SourceBuffer` (#1374). Step 10, part 2: `AnimationEvent` and `TransitionEvent` (#1375). Step 7a, the player in `bare-media` (#1376). Step 7b, the media element on the player (#1377). WebM blocks with no duration (#1378). Step 8, video frames in paint (#1379). YouTube plays in a real window. YouTube ads cut from the player data (#1380, M6). Real-window check (2026-12-23): a 3.5 min video plays for 60 s with sound and no ad, and a seek on the progress bar resumes play at the new time.

Next step: none open for YouTube play. The stall of about 5 s did not occur again (see 2026-12-23-youtube-stall.md).
