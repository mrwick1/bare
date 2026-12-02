# Emulation: end to end and tool texts (2026-12-02)

## End to end

Binary: `bare-mcp`, release build of `d1785f7a` (origin/main with PRs a1, a2, b and c), run over stdio. The page is a local file served by a Python server on 127.0.0.1 (a secure context), with a dark-mode rule, a `(pointer: coarse)` rule, a button with a click handler and a `touchstart` listener. One `open` with `device: "Pixel 7"`, `color_scheme: "dark"`, `timezone: "Asia/Kolkata"`, `locale: "fr-CA"` and `geolocation: {latitude: 48.85, longitude: 2.35, accuracy: 25}`.

| Check | Result |
| --- | --- |
| `innerWidth, innerHeight, devicePixelRatio, screen.width, screen.height` | `412,839,2.625,412,915` |
| `(pointer: coarse)`, `(hover: none)` | `true,true` |
| `(prefers-color-scheme: dark)` and `body` background | `true`, `rgb(17, 17, 17)` |
| `navigator.maxTouchPoints`, `'ontouchstart' in window`, `typeof Touch` | `5,true,function` |
| `navigator.userAgent` | the Pixel 7 string |
| `navigator.language` and `languages` | `fr-CA`, `fr-CA+fr` |
| noon UTC of 15 January as local time, and `Intl` zone | `17:30`, `Asia/Kolkata` |
| `getCurrentPosition`, permission granted by the position | `ok:48.85,2.35,25` |
| `act click` on the button | the page got `click` with `pointerType` touch, and one `touchstart` |
| `emulate geolocation_permission: denied`, then read | `err:1:User denied Geolocation` |
| `emulate geolocation_permission: granted, geolocation: null`, then read | `err:2:Position unavailable` |
| `emulate color_scheme: light, timezone: America/New_York` | dark `false`, local hour `7` |
| the page request | `User-Agent` of the Pixel 7, `Accept-Language: fr-CA,fr;q=0.9` (sent to 127.0.0.1) |

Not seen in this run: `sec-ch-ua-mobile` (the page is http, and hints go to https only), a window (headless only), Windows.

## Tool texts

- The text of `emulate` listed seven fields and said that the state "stays for later opens". That was wrong since a1: a new `open` starts a new session with only the fields of its own call. The texts of `open` and `emulate` now say so, and list all eleven fields.
- `emulate` says what changes at once (`languagechange`, the zone, `Accept-Language`, watchers, `PermissionStatus`).
- `act` says that `click` is one tap with touch emulation, `dblclick` is two taps, and `hover` sends no event.
- Test: `mcp/tests/emulation_texts_tests.rs` checks the schema and the texts through `tools/list`.
