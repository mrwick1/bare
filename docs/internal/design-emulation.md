# Design: device and locale emulation for agents

Status: approved. Owner approved 2026-12-02, recommendations taken (design A; section 11 answers: touch in the first release, as PR a2; a non-Chrome string has no client hints; no new locale data; report-only scale factor; `emulate` is a new tool). Build state is in `docs/internal/progress/`.
Facts below are from `origin/main` at `f5aa05af`. A claim that was not checked is marked "to verify".

## 1. Problem

An agent tests a responsive or localized web app through `bare-mcp` (the offstage `browser_*` tools). Today `open` takes only
`width` and `height`. An agent cannot test:

- a phone: user agent, device pixel ratio, touch, `(pointer: coarse)`, `(hover: none)`;
- dark mode (`prefers-color-scheme`) or reduced motion (`prefers-reduced-motion`);
- a timezone, a locale (`navigator.language`, the `Intl` default, `Accept-Language`);
- a geolocation.

Playwright has these as context options: `viewport`, `deviceScaleFactor`, `isMobile`, `hasTouch`, `userAgent`, `colorScheme`,
`reducedMotion`, `locale`, `timezoneId`, `geolocation` with the `geolocation` permission. The old Chrome path of offstage had
`devtools_emulate`. Testers used it (beta ticket OFS-30) and lost it when Bare became the browser.

Goal: the same options on `open`, a way to change them on a live session, and zero cost on a session that sets none.

## 2. Current state

### 2.1 Size

- `bare-mcp` reads `width` and `height` in `options()` (`crates/mcp/src/main.rs:1614`) into `bare_drive::run::Options.size`
  (`crates/drive/src/run.rs:54`). The schema is in `common` (`main.rs:1854`), which every session tool shares.
- `Host::open` (`run.rs:136`) opens a headless `Page` on the calling thread, or a `Remote` (a window) that runs the page on its own
  thread (`control.rs`, "Transport"). `Host::run` (`run.rs:162`) runs a closure on the page in both cases.
- `Page::live_session` copies the size into `SessionConfig.viewport` (`page.rs:571`). The session applies it with
  `Browser::set_viewport` (`browser_session.rs:986`). A window resize calls the same function (`page.rs:1468`).
- `set_viewport` stores the size in `plat.s.viewport` and evaluates every live `MediaQueryList` (`browser_platform.rs:443`).
- The size is in the render key (`browser_ui.rs:1385`), so a new size cascades and lays out again.
- `window.innerWidth` reads the size (`browser_scroll.rs:819`). `window.screen` is a constant 1280 x 800
  (`browser.rs:1330`), whatever the viewport is. `devicePixelRatio` is the constant 1 (`browser_basics.rs:95`). Layout and paint
  work in device pixels that equal CSS pixels (`browser_resize.rs:17`).
- The header of `browser_platform.rs:8` says that `window.innerWidth` does not exist. The code has it. The code wins.

### 2.2 Media queries

- `bare_css::at_rules::media_matches(prelude, viewport)` (`at_rules.rs:40`) is the one evaluator. The cascade calls it for `@media`
  (`cascade.rs:1164`) and for `<link media>` and `<style media>` (`cascade.rs:3698`, `browser_loader/sheets.rs:418`,
  `browser_loader/preload.rs:116`). `matchMedia` calls it (`browser_platform.rs:293`).
- `prefers-color-scheme` compares with `color_scheme()` (`at_rules.rs:123`). That is a process-wide `AtomicBool`
  (`at_rules.rs:31`). Only the window sets it, from the desktop (`main.rs:362`).
- `prefers-reduced-motion` is true only for `no-preference` (`at_rules.rs:124`). `hover` is true only for `hover`, and `pointer`
  only for `fine` (`at_rules.rs:128`). `resolution` compares with the constant 1.0 (`at_rules.rs:123`).
- The rule sets are shared by a thread-local cache keyed by the viewport and the sheet text (`rule_cache.rs:145`,
  `browser_computed.rs:608`, `RuleSet::built_from` at `cascade.rs:948`). Another media value is not in that key.

### 2.3 Identity, locale, timezone

- `USER_AGENT` is one `&'static str` (`browser_web.rs:56`). `navigator.userAgent` and `appVersion` read it
  (`browser_web.rs:414`, `browser_basics.rs:369`). `userAgentData` has constant brands, `mobile` false and platform "Linux"
  (`browser_web.rs:59` to `browser_web.rs:61`).
- On the wire, `wire_identity()` (`browser_web.rs:65`) gives a `bare_net::http::Identity`. Four places set it on a client:
  `browser_session.rs:720`, `browser_loader.rs:770`, `browser_fetch.rs:591` and `browser_fetch.rs:2824`.
- `navigator.vendor`, `appVersion` and `maxTouchPoints` are data properties on `Navigator.prototype`, defined once at install
  (`browser_basics.rs:365` to `browser_basics.rs:372`). They are not getters. A live change must define them again.
- `navigator.language` is the constant "en-US" (`browser_web.rs:703`). `navigator.languages` is a made array (`browser_web.rs:708`).
- `Accept-Language` is the constant `en-US,en;q=0.9` (`http.rs:1461`). The client sends it unless the request sets it. It sends
  none to a loopback host (`http.rs:1495` and `http.rs:1526`). A local test page gets no header today.
- `Date` finds its zone once per thread from `TZ`, else the OS, else UTC (`bi_date.rs:134`). The cell is a thread-local. The
  setter `set_local_zone` is `#[cfg(test)]` (`bi_date.rs:147`). `Intl.DateTimeFormat` reads the same cell when `timeZone` is not
  given (`bi_intl_date.rs:37`).
- `Intl` picks the locale as `tags.iter().find_map(intl::lookup).unwrap_or(0)` (`bi_intl.rs:354`). Index 0 is "en-US". The
  data has five locales only: `en-US`, `en`, `en-CA`, `en-IN`, `en-GB` (`crates/intl/src/intl_data.rs:5`). Any other tag
  formats as `en-US` today.

### 2.4 Pointer, touch, permissions

- `maxTouchPoints` is the constant 0 (`browser_basics.rs:372`). There is no `TouchEvent`, `Touch`, `TouchList` or `ontouchstart`
  in the engine (searched `crates/*/src`; the only hit is a name list in `crates/drive/src/snap.rs:189`).
- `act click` makes window events. The press runs `pointerdown`, then `mousedown`, `focus`; the release runs `pointerup`,
  `mouseup`, `click` (`browser_ui.rs:567` to `browser_ui.rs:600`). `PointerEvent.pointerType` is `"mouse"` unless an init sets it
  (`browser_ui.rs:258`).
- A permission is stored per origin in the `WebStorage` of the session and saved in the profile (`permissions.bin`,
  `profile.rs:50`). `Browser::set_permission(origin, name, state)` (`browser_notification.rs:916`) sets any name and fires
  `change` at the live `PermissionStatus` objects. `bare-mcp` exposes it only for `notifications` (`main.rs:1109`).
  `geolocation` is in the list of names that `permissions.query` accepts (`browser_notification.rs:48`).
  A name with no decision is "denied", so a page never sees "default" (owner, 2026-11-26).
- `navigator.geolocation` does not exist (searched `crates/*/src`).

### 2.5 Threads

Each live session of `bare-mcp` has its own worker thread (`main.rs:341`). A window page runs on its own thread
(`control.rs`, "Transport"). The rule cache and the `Date` zone are thread-locals. So a thread-local is per session, if a new `open`
on the same thread resets it. The engine can also use helper threads (parse-ahead, fetch workers). Checked in a1: none of them
evaluates a media query. A Web Worker runs on its own thread with its own `Dom` and thread-locals, so it takes the emulation explicitly
(`browser_child_thread.rs`). Checked in b: the local zone (`bi_date::local`) is read only by `Date` and `Intl.DateTimeFormat` calls of a script, on the
thread of that script. Parse-ahead, the fetch threads, the download threads and the WebSocket threads run no script, so none reads it.

## 3. Limits found that change the design

1. `Intl` has data for five English locales only. A `locale` of `de-DE` can change `navigator.language`, `Accept-Language`
   and the tag, but not the format of a number or a date. New locale data costs binary size. It is a separate design.
2. There is no `<meta name="viewport">` handling. A real phone lays out a page with no such tag at 980 px. Bare would lay it out at
   the device width. `isMobile` here does not scale the layout viewport.
3. `window.screen` is constant. With a device it must report the device size.
4. There is no touch event interface at all.
5. `Accept-Language` is not sent to loopback. A test of the header on a local page needs the header sent when emulation sets it.
6. `color_scheme()` is process-wide. Two sessions with different schemes would fight.

## 4. Tool shape

### 4.1 `open`

New optional fields. They are not in `common`: only `open` gets them, so the other tools keep their schema size.

| field                    | type                                 | effect                                                                                                     |
| ------------------------ | ------------------------------------ | ---------------------------------------------------------------------------------------------------------- |
| `device`                 | string                               | a preset (4.4). Explicit fields below override it.                                                         |
| `color_scheme`           | `light` \| `dark` \| `no-preference` | `prefers-color-scheme`                                                                                     |
| `reduced_motion`         | `reduce` \| `no-preference`          | `prefers-reduced-motion`                                                                                   |
| `user_agent`             | string                               | `User-Agent`, `navigator.userAgent`, `appVersion`                                                          |
| `device_scale_factor`    | number, 0.5 to 8                     | `devicePixelRatio`, `resolution` media feature                                                             |
| `is_mobile`              | bool                                 | `userAgentData.mobile`, `sec-ch-ua-mobile`, `screen` size, `(pointer: coarse)` unless `has_touch` is false |
| `has_touch`              | bool                                 | touch (section 6)                                                                                          |
| `locale`                 | BCP 47 string                        | `navigator.language(s)`, `Accept-Language`, the `Intl` default tag                                         |
| `timezone`               | IANA name                            | `Date` and `Intl` local zone                                                                               |
| `geolocation`            | `{latitude, longitude, accuracy?}`   | `navigator.geolocation` (section 8)                                                                        |
| `geolocation_permission` | `granted` \| `denied`                | default `granted` when `geolocation` is given, else not set                                                |

`width` and `height` stay as they are. A preset sets them when the call does not.

### 4.2 `emulate` (new tool)

`emulate {session?, <the same fields>, reset?: true}` changes a live session and returns the full state that is now in force, and the
list of fields that need a reload. `reset: true` clears every field. A new tool is better than an `act` op for three reasons:
the setting belongs to the session and not to the page; `act` returns a page-change receipt that is empty here; and the `act`
schema is already the largest in the list. The tool adds one entry to `tools/list` (estimate: 150 tokens).

`open` and `emulate` share one parser, `emulation_from(args) -> Result<Emulation, String>`, in `crates/mcp`.

### 4.3 What applies at once and what needs a reload

| field                                   | on a live session                                       | why                                                                   |
| --------------------------------------- | ------------------------------------------------------- | --------------------------------------------------------------------- |
| `width`, `height` (through `emulate`)   | at once                                                 | `set_viewport` exists                                                 |
| `color_scheme`, `reduced_motion`        | at once                                                 | media re-evaluated, `change` fires at each `MediaQueryList`           |
| `device_scale_factor`                   | at once for `devicePixelRatio` and `resolution` queries | `change` fires. `srcset` choice of loaded images stays                |
| `geolocation`, `geolocation_permission` | at once                                                 | a watcher gets the new position, `PermissionStatus` gets `change`     |
| `timezone`                              | at once for later `Date` calls                          | a `DateTimeFormat` that exists keeps its zone                         |
| `locale`                                | `Accept-Language` and `navigator.language` at once      | an `Intl` object that exists keeps its locale. `languagechange` fires |
| `user_agent`, `is_mobile`               | next request and next `navigator` read                  | the page may have read them at boot                                   |
| `has_touch`                             | next document                                           | `ontouchstart in window` is read at boot                              |

The reply names each field of the last two rows as "reload to apply". Playwright changes the viewport, the media features
and the geolocation on a live page, but not the locale, the timezone or the user agent.

### 4.4 Device presets

A const table in `crates/mcp/src/devices.rs`, so the engine crates carry no preset data. About six entries: iPhone 15,
Pixel 7, Galaxy S9+, iPad Pro 11, iPad Mini, Desktop 1080p. Each has the viewport, the scale factor, `is_mobile`, `has_touch`, the user
agent and `platform`. The values and the user agent strings come from the Playwright device list (Apache-2.0). Checked in a1: each string against the
local copy of the list in `playwright-core` 1.58.2 (not against the current list). `emulate {device: "list"}` is not needed: the schema enum names them.

### 4.5 Not in this design

`run_suite` and the step language. A suite worker is a `bare-drive` process with `--size`. It would need `--emulate JSON`. The
step language could get an `emulate` line. Both are small, and are a follow-up when a tester asks.

## 5. Designs compared

### Design A: an `Emulation` value, applied to thread-locals and to the `Dom` (recommended)

One struct `Emulation` (all fields `Option`) in `crates/bare/src/emulation.rs`. `Options` gets `emulation: Option<Arc<Emulation>>`,
default `None`. `Browser::set_emulation(&Emulation)` applies it:

- media bits: `bare_css::at_rules` replaces the `DARK` atomic with a thread-local `Cell<u16>` of flags (scheme, reduced motion,
  pointer, hover) and one `f32` for the scale factor. `media_matches` reads it, as it reads `DARK` now;
- the rule cache key (`rule_cache::key`) mixes the flags in, so two media values never share a set;
- `bi_date` gets a public `set_local_zone(Option<&str>)` (it is `#[cfg(test)]` now), and `bi_intl` gets a thread-local default
  locale tag, used when the caller gives no tag;
- the `Dom` holds the `Option<Rc<Emulation>>` that `navigator`, `screen`, `devicePixelRatio`, `geolocation` and the permission
  lookup read;
- `Identity` gets an owned user agent and an optional `Accept-Language`. `wire_identity(emu)` builds it. The four callers pass
  the emulation of the `Dom`.

Every `open` calls `set_emulation` (with `None` too), so a thread that served an emulated session does not leak it to the next.
Complexity: the media evaluation does one thread-local read, the same cost as the atomic read now. A getter of `navigator` does one
`Option` test. Memory: one pointer in the `Dom`. Files: about 12, in `css`, `bare`, `vex`, `net`, `drive`, `mcp`.

### Design B: an explicit environment parameter

Replace `viewport: (f32, f32)` with `&MediaEnv` (viewport plus the flags) in `media_matches`, `RuleSet::new`, `rule_cache::key`,
`built_from`, `Cx` and the callers. Pass the zone and the locale to the `Realm` as fields.
Correct and testable with no ambient state. The cost: a type change in the hot cascade structs (`Cx` is built at `cascade.rs:1381`; to verify how often), the 47 mentions of `viewport` in `crates/css/src` and the 5 callers of `media_matches` outside tests, and a Realm field that every new document must copy from
the session. The gain over A is purity only: the thread model of section 2.5 already makes A safe. Rejected for size and for the
risk to the style and layout cost rows.

### Design C: a script that the session injects before the page runs

Override `navigator.*`, `matchMedia`, `Date` and `Intl` in JavaScript. Smallest diff. It cannot change an `@media` rule, a
`<link media>`, `Accept-Language`, `User-Agent` on the wire, or `Intl` internals. It breaks `Function.prototype.toString`
and property descriptors, which a fingerprinting page reads. It also costs a script run on each document. Rejected: it fails the
main case, CSS.

|                                      | A                                         | B                                                         | C                       |
| ------------------------------------ | ----------------------------------------- | --------------------------------------------------------- | ----------------------- |
| CSS `@media`, `<link media>`         | yes                                       | yes                                                       | no                      |
| `Accept-Language`, wire `User-Agent` | yes                                       | yes                                                       | no                      |
| `Date`, `Intl` zone and locale       | yes                                       | yes                                                       | partly                  |
| one session per thread is safe       | yes (reset at `open`)                     | yes                                                       | yes                     |
| size, estimated                      | 600 to 900 lines in three PRs             | 1,200 or more                                             | 300                     |
| unset path cost                      | one TLS read where one atomic read is now | one more argument in `Cx`                                 | one script per document |
| risk to cost rows                    | `platform_load media`, `sheets_load`      | `style_load`, `sheets_load`, `platform_load`, layout rows | `session_load`          |

Recommendation: Design A.

## 6. Touch

`has_touch` adds, and only when set:

1. `navigator.maxTouchPoints` is 5.
2. `ontouchstart` (and the other `on...` touch handlers) exists on `window`, `document` and `Element`, as `null`. Chrome has them when touch is on.
   `'ontouchstart' in window` is true.
3. Media: `(pointer: coarse)`, `(any-pointer: coarse)`, `(hover: none)`, `(any-hover: none)` match, and `(pointer: fine)` and
   `(hover: hover)` do not.
4. `act click` and `act dblclick` run the touch sequence: `pointerdown` (`pointerType: "touch"`), `touchstart`, `pointerup`,
   `touchend`, then the compatibility `mousedown`, `mouseup`, `click`. This is the order of the Pointer
   Events spec for a tap. Built in a2 and not compared with Chrome (the toolchain has none). The compatibility `mouseover`, `mousemove` and the
   `pointerover` family are not sent. `act hover` runs no
   touch event and no `mouseover` (a phone has no hover). The code is in `browser_ui.rs` around line 567, behind a flag test.
5. A minimal `TouchEvent` with `touches`, `targetTouches` and `changedTouches` as arrays of plain `Touch` objects (`identifier`,
   `target`, `clientX`, `clientY`, `pageX`, `pageY`, `screenX`, `screenY`). No multi-touch, no swipe or pinch in this design.

Item 5 is the largest part. It is its own PR (PR a2), so a1 stays small. Without `has_touch`, none of these exist, as today.

## 7. The other options

- Colour scheme and reduced motion: the flags of Design A. `change` events through the existing `set_viewport_inner` loop, renamed
  `set_media_environment` (it re-evaluates all lists and fires). A `color-scheme` CSS property and the dark look of form controls
  are not implemented today (to verify). They are not part of this work.
- Scale factor: report-only in this design. `devicePixelRatio`, `matchMedia("(resolution: 2dppx)")` and `(min-resolution)` read it. Layout
  and paint stay at 1x. A screenshot is at CSS size. Painting at 2x is a separate change in `paint` and in the capture path.
  Image `srcset` and `image-set()` choose by the factor if the chooser reads one value (checked in a1: `images.rs` takes the first URL of a `srcset` and reads no descriptor, so the factor changes no choice).
- User agent: the string, `appVersion` (already derived from it, as a data property: see 2.3) and the `User-Agent` header. The client hints follow: with
  `is_mobile`, `sec-ch-ua-mobile` is `?1` and `userAgentData.mobile` is true. If the string has "Android", the platform is
  "Android". If it has "iPhone" or "iPad", `userAgentData` is `undefined` and the client hints are not sent (Safari has none). That
  is the default. The owner may prefer to keep Chrome hints for every string. See section 11, question 2.
- Locale: `navigator.language` is the first tag, `navigator.languages` is the list (the tag, then its language alone, as the default
  `en-US`, `en` is now). `Accept-Language` is `tag,lang;q=0.9`. The `Intl` default tag is the tag. For a tag with no data, the format data is `en-US` (limit 1 of section 3).
  Checked in b: `Intl.DateTimeFormat().resolvedOptions().locale` says `en-US` for `fr-CA`, not the tag. That follows ECMA-402 (the locale it resolved).
  `Intl.NumberFormat` has no `resolvedOptions` today. The tag reaches an `Intl` object only when the page gives no locale. Send
  `Accept-Language` also to loopback when set (limit 5). Built in b: `Identity::accept_language` is sent to every host, loopback too.
- Timezone: `bare_vex::set_zone` (built in b; `bi_date::set_local_zone` is test only). Both `Date` and `Intl.DateTimeFormat` read it. An invalid name is an error
  from the tool, as Playwright gives.

## 8. Geolocation

- `navigator.geolocation` is a lazy getter, made on the first read, as `userAgentData` and `permissions` are. It has
  `getCurrentPosition(ok, err?, opts?)`, `watchPosition(ok, err?, opts?)` (an integer id) and `clearWatch(id)`. A position is a
  `GeolocationPosition` with `coords` (`latitude`, `longitude`, `accuracy`, `altitude` null, `altitudeAccuracy` null, `heading`
  null, `speed` null) and `timestamp`. An error is a `GeolocationPositionError` with `code` and `message`.
- Order of the checks, as Chrome does: the permission, then the position.
  - permission not granted: error code 1 (`PERMISSION_DENIED`), delivered in a later task;
  - granted and no position set: code 2 (`POSITION_UNAVAILABLE`);
  - granted and a position: the success callback, in a later task.
- Permission lookup: `emulation.geolocation_permission` first (session-wide, any origin, not saved in the profile), else the
  store (`WebStorage::permission`, per origin). `permissions.query({name: "geolocation"})` uses the same lookup (built in c: `prompt` with no decision, as before; the position read still gives code 1).
  `Browser::set_permission(origin, "geolocation", ...)` already works, so a per-origin tool op is possible later.
- `emulate {geolocation}` calls each watcher again with the new position. `timeout` and `maximumAge` are read and not used
  (`maximumAge` 0 is the default; the position is always at hand).
- Without `geolocation` and without a decision: code 1, as for notifications. Not checked against Chrome headless (no Chrome ran in c): it stays "to verify".
- Built in c: `shims/geolocation.js` and `browser_geolocation.rs`. The shim runs at the first read of `navigator.geolocation` or of one of the four
  globals. The result comes in a timer task of 0 ms. A page that is not a secure context gets code 1 with the Chrome text. A live change of the position
  or of the permission calls each watcher and fires `change` at the `PermissionStatus` objects whose state moved (`fire_permission_changes`, shared
  with `Browser::set_permission`). A worker has no `navigator.geolocation` yet.

## 9. Cost

Rule: zero cost for a session that sets nothing.

| place                                             | no option set                                                                               | cost with an option set         |
| ------------------------------------------------- | ------------------------------------------------------------------------------------------- | ------------------------------- |
| `media_matches`                                   | one thread-local read (the `DARK` atomic read now)                                          | same                            |
| `rule_cache::key`                                 | one more `u16` in the hash                                                                  | same                            |
| `Dom`                                             | one `Option<Rc<..>>` of 8 bytes                                                             | one small struct                |
| `navigator`, `screen`, `devicePixelRatio` getters | one `Option` test per call, off the hot path                                                | a field read                    |
| `Date`, `Intl`                                    | none. The thread-local zone cell is unchanged                                               | one `set_local_zone` per `open` |
| `Accept-Language`, `User-Agent`                   | the same `&'static` constants. `Identity.user_agent` changes from `&'static str` to a `Cow` | an owned string                 |
| `tools/list`                                      | `open` grows by an estimated 400 tokens. `emulate` adds an estimated 150                                  | n/a                             |

The cost gate (`tools/js/cost_matrix.sh -g`) rows to run, by subsystem touched:

- PR a1: `platform_load`, `sheets_load`, `style_load`, `session_load`, `web_apis_load`, `loader_load`.
- PR a2: `focus_load`, `handler_load`, `browser_load event`, `web_apis_load`.
- PR b: `web_apis_load`, `fetch_load`, `loader_load`, and a Vex `Date` micro row if `bi_date` changes the hot path (it should not).
- PR c: `web_apis_load`, `platform_load`.

Each PR records its rows in a new progress file. A row over the rule is recorded there and not blocked (rapid mode).

## 10. Build plan

Stop condition per PR: about 700 lines. Tests are in new files, `<module>_emulation_<topic>_tests.rs`. Each option has three kinds
of test: the media query matches, the JavaScript value reads back, the request header is sent. A headless end-to-end run against the release
`bare-mcp` on a local page closes each PR.

| PR  | content                                                                                                                                                                                                                                        | size, estimated                           |
| --- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------- |
| a1  | `Emulation`, `Options.emulation`, `open` fields, `emulate` tool, colour scheme, reduced motion, user agent and hints, scale factor, `is_mobile` (flags, `screen`), `has_touch` media and `navigator` part (items 1 to 3 of section 6), presets | 500 to 700. Split off the presets if over |
| a2  | touch events and `act click` touch sequence (items 4 and 5)                                                                                                                                                                                    | 300 to 450                                |
| b   | locale and timezone                                                                                                                                                                                                                            | 250 to 400                                |
| c   | geolocation and permission                                                                                                                                                                                                                     | 400 to 600                                |

Order: a1, a2, b, c. a1 builds the plumbing that the others use.

## 11. Open questions for the owner

1. Is touch (a2) in the first release, or after b and c? The brief put touch in (a). It is the largest single item.
2. User agent hints for a non-Chrome string (default in section 7: no `userAgentData`, no `sec-ch-ua` for iPhone and iPad). Or keep the
   Chrome hints for every string?
3. Locale data: is a second design for German, French, Spanish, Japanese and others wanted? It adds binary size.
4. `device_scale_factor`: is report-only enough, or must screenshots render at 2x?
5. Is `emulate` as a new tool right, or should it be an `act` op?

## 12. Not covered and not checked

- Window mode (`window: true`): the design applies the emulation inside the page thread at the start. Not built, not checked.
- Frames, workers and service workers: `navigator` in a worker (`browser_worker.rs`) and in a cross-origin frame must read the
  same emulation. Checked in a1: a worker has its own `Dom` and takes the emulation at start (`browser_child_thread.rs`); a worker that started before a live `emulate` keeps its old values. A frame takes the emulation of its parent (`browser_child.rs`).
- `Sec-CH-UA-*` for `fetch` from a worker (`browser_fetch.rs:591`, `:2824`) must use the emulated identity. Listed in 2.3.
- Orientation (`orientation: landscape` follows the size today), `screen.orientation`, `prefers-contrast`, `forced-colors`,
  `prefers-reduced-data`, `offline`, `extraHTTPHeaders` and `permissions` other than `geolocation`: not in this design.
