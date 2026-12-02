# Emulation, PR a1: device, colour scheme, reduced motion, user agent, scale factor, mobile and touch media (2026-12-02)

Design: `design-emulation.md` (owner approved 2026-12-02, recommendations taken). This is PR a1 of four (a1, a2, b, c).

## What changed

- `bare::Emulation` (`crates/bare/src/emulation.rs`): `dark`, `reduced_motion`, `user_agent`, `platform`, `device_scale_factor`, `is_mobile`, `has_touch`, `screen`. `Browser::set_emulation` applies it. A live change clears the computed cache, bumps `sheet_gen`, and re-evaluates the media lists. `change` fires at each list that flips.
- Media features (`css/src/at_rules.rs`): `Prefs` is a thread-local. `prefers-color-scheme`, `prefers-reduced-motion`, `pointer`, `any-pointer`, `hover`, `any-hover`, `resolution`. The rule cache key and `RuleSet` hold `Prefs::key()`. It is 0 with no option set.
- JavaScript: `devicePixelRatio`, `screen`, `navigator.userAgent`, `appVersion`, `platform`, `maxTouchPoints`, `userAgentData`. A Safari string (iPhone, iPad) has `userAgentData` undefined. An Android string gives the platform "Android".
- Wire: `Identity.user_agent` is a `Cow`. `sec-ch-ua-mobile` follows `is_mobile`. A `user_agent` with a control character or over 1024 bytes is rejected.
- Plumbing: `SessionConfig.emulation`, `Session::set_emulation`, `Page::set_emulation`, and an `emulation` argument of `Page::open_in_with`, `reopen_in_with` and `Remote::open_with`. The argument makes the first document request carry the emulated `User-Agent`. A later `set_emulation` on the open page was too late for it (the download starts in `open`).
- Frames take the emulation of their parent. A Web Worker takes it at start (it has its own `Dom` and thread-locals).
- MCP: `open` takes `device`, `color_scheme`, `reduced_motion`, `user_agent`, `device_scale_factor`, `is_mobile`, `has_touch`, `width`, `height`. New tool `emulate` (a live session; `null` clears a field; `reset`). Six presets in `crates/mcp/src/devices.rs`.
- An `open` starts a new session, so it has the emulation of its own arguments only. `emulate reset` keeps the page size (design 4.2).
- The touch handler names (`ontouchstart` and others) exist with touch on. The touch events themselves are PR a2.

## Tests

- `css/tests/media_prefs_tests.rs` (5), `bare/src/emulation_media_tests.rs` (8), `mcp/tests/emulation_tests.rs` (4). All pass.
- They cover: the media query matches, the JavaScript values, a live change that cascades again and fires `change`, `None` that gives the real browser back, the Safari string, the wire identity, and the request header on a local server.
- Failures found and fixed on the way: `ontouchstart` was missing on `window` (the lazy handler lookup had no touch list); the first document request carried the default `User-Agent` (see Plumbing).

## Cost rows

Machine: archMachine. Base: `edf073cf` (origin/main). New: `bce339d1`. Release builds of `-p bare --examples`. 42 rows (`platform_load`, `sheets_load`, `style_load`, `session_load`, `web_apis_load`, `loader_load`), 3 runs each, glibc. No emulation option set. No row is over +0.5%, so jemalloc did not run. Mean -0.038%. Highest: `web_apis_load segmenter 1` +0.148%, `segmenter 10` +0.144%, `platform_load query 1` +0.137%. Lowest: `platform_load media 10` -0.325%. `focus_load`, `handler_load`, `fetch_load` are not in a1 (PR a2 and b).

## Source size

Source: 631 added and 74 removed lines. Tests: 387 added lines.

## Not tested

Windows. A real page on Chrome or Safari (nothing was compared with them). `window: true`: the emulation goes in at open, with no test. A `<link media>` sheet that was not fetched at load is not fetched after a live scheme change (the same as for a resize today). A Web Worker that started before a live `emulate` keeps its old values. Painting at the scale factor (report-only by design). Touch events (PR a2), locale and timezone (PR b), geolocation (PR c).
