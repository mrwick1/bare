# The Mac window

`bare --window URL` opens a real window on a Mac with Apple silicon. This is phase 3 of `design-macos.md`, items 1 to 3.

## Design

- `cocoa.rs` calls AppKit through `objc_msgSend`. It opens AppKit at run time, so a headless program does not load it. There is no new dependency.
- An observer of the run loop does one round (events, `App::tick`, one draw) before the loop sleeps. It also runs during a live resize.
- `CADisplayLink` gives the frame time. It is paused when there is nothing to draw.
- The pixels are in an `IOSurface`, which the layer shows with no copy. A row must be a multiple of 16 bytes. With another row length the layer drew nothing.
- There are three buffers. The window server still holds the second one at the next frame: two buffers gave 60 to 66 frames each second on a 120 Hz screen, three gave 117 to 120.
- Command takes the place of Control for the default actions. The page sees the real keys. Control still works.
- AppKit keeps Ctrl+Tab for its own focus order, so `send_event` gives it to the view.
- Dark mode comes from `AppleInterfaceStyle`.

## Measurements

MacBook, 1512x982 points, scale 2, 120 Hz, over SSH, with a person at the machine.

- `cocoa_live` (debug build), 5 runs of the three-buffer version: 117 to 120 frames each second in the animation. In the 4 runs with a still pointer, 4 rounds of the loop in 2 idle seconds.
- Release build, one run each, 15 s after start: `example.com` 40 MB footprint, Hacker News 38 MB, a Wikipedia article 87 MB, a GitHub repository 114 MB.
- Idle CPU over 10 s: 0.00 s for three of these pages. Hacker News used 0.70 s in that run. In a second run it used 0.04 s while the pointer moved, and 0.00 s in the 16 s with a still pointer.

## Tests

- `mac_keys_tests.rs` and `browser_ui_mac_key_tests.rs`: the key map and the shortcuts, on every system.
- `cocoa_live.rs`: a real window with posted events: sizes, frame rate, idle, keys, clicks, clipboard, close. It runs only with `BARE_WINDOW_LIVE=1`.

## Not tested

- The look of the picture: SSH has no permission to capture the screen. A person must look at it.
- A real trackpad, a second screen with another scale, and a debug build of the browser (the main thread has a stack of 8 MiB).

## Gaps

- No sandbox on a Mac. The program says so on stderr.
- No sound, no file dialog, no input method and no dead keys.
- The user agent still says Linux, so a site shows Control shortcuts.
- No `Bare.app`.
