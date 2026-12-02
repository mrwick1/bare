# Emulation, PR b: locale and timezone (2026-12-02)

Design: `design-emulation.md` sections 4.3 and 7. Builds on `2026-12-02-emulation-a2.md`.

## What changed

- `Emulation` has `locale` and `timezone`. The MCP `open` and `emulate` take `locale` (a BCP 47 tag, made canonical) and `timezone` (an IANA name). A bad value is an error that names the field. A JSON `null` or an empty text clears a field.
- Timezone: `bare_vex::set_zone` and `is_zone`. `Browser::set_emulation` sets the zone of the thread. `Date` and `Intl.DateTimeFormat` read it at once. A page that read a value keeps it.
- Locale: `navigator.language` is the tag. `navigator.languages` is the tag, then its language (`fr-CA`, `fr`), one frozen array that stays the same object until the locale changes. `new Intl.X()` with no locale takes the tag (`bare_vex::set_default_locale`). `languagechange` fires at the window on a live change.
- Wire: `Identity::accept_language` (`fr-CA,fr;q=0.9`, or `de`). It is sent to every host, loopback too. With no locale, the header stays `en-US,en;q=0.9`, and not to loopback.
- Fix in `net/parallel.rs`: a pooled worker kept the identity of the session that made it. A new `open` on the same server sent the `User-Agent`, the hints and the language of the first session. `spawn_at` now gives the job the identity of the client that spawned it, as it does for the jar and the site. This also fixes the `User-Agent` of PR a1.

## Design items checked

- The local zone is read only by `Date` and `Intl.DateTimeFormat` calls of a script, on the thread of the script. No helper thread reads it.
- `Intl.DateTimeFormat().resolvedOptions().locale` says `en-US` for a tag with no data. The design said "the tag". The code follows ECMA-402 (the resolved locale), so the doc says so now. `Intl.NumberFormat` has no `resolvedOptions`.
- `Accept-Language` to loopback: sent when the emulation sets it (tested with a local server).

## Tests

- `bare/src/emulation_locale_tests.rs` (6) and `mcp/tests/emulation_locale_tests.rs` (3). All pass. The a1 and a2 tests still pass.
- The first MCP run failed: the second `open` sent the language of the first. A debug log showed the stale identity at the request, and `parallel.rs` was the cause (see above).

## Cost rows

Machine: archMachine. Base: `a30faa3a` (origin/main). New: the merge of that commit into `feat/emulation-b`. Release builds of `-p bare --examples`. 26 rows (`web_apis_load`, `fetch_load`, `loader_load`), glibc. No emulation option set. No row is over +0.5%, so jemalloc did not run. Mean +0.032%. Highest: `fetch_load bytes 10` +0.264%. Lowest: `fetch_load objects 1` -0.065%.

## Source size

Source: 136 added lines. Tests: 240 added lines.

## Not tested

Chrome: nothing was compared. A `Date.prototype.toLocale*String`, `Number.prototype.toLocaleString` and `localeCompare` call does not follow the locale (en-US forms). `Intl` has data for five English locales only, so a `fr-CA` page formats as en-US. A worker that started before a live `emulate` keeps its old zone and tag. A zone with an unusual rule (a past or future change) beyond what the tzdata of Bare holds. `languagechange` in a worker. Windows.
