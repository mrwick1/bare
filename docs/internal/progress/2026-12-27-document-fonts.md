# `document.fonts` and `FontFace` on the real face set

Steps 5 and 6 of [design-web-fonts.md](../design-web-fonts.md). Branch `feat/document-fonts`, built on `7cd6d57b`.

## What changed

- `FontFace` and `document.fonts` read and drive the real face set. `status`, `loaded`, `load()`, `check()`, `ready` and the three events follow the loader.
- `document.fonts` lists the faces of the `@font-face` rules in sheet order, then the faces of scripts.
- `new FontFace(family, ArrayBuffer or view)` decodes at once (`fonts::decode`, `tables_of`). The face matches text after `document.fonts.add()`, in the same script turn.
- Descriptors use the parser of `css/src/font_face.rs`. A wrong value follows the spec: a setter throws `SyntaxError`, a constructor gives a face with status `error`.
- A page that never reads a font API name pays nothing: the source does not run, `Link::watch` stays false, no wake and no extra frame.

## Design: one `Link` for each document

The `Dom` makes one `Rc<Link>` (`fonts_link.rs`). `Page::Fonts` adopts it. The link owns the face set (the layout registry), the tables of loaded faces, the script faces and a mailbox (`began`, `asked`).

Why this and not a copy on the page: `add()` must change the set inside the script call. The next `offsetWidth` in the same script must see the face. A copy on the page with a message each tick would lag by one tick.

- Downloads, the queue and the limits stay on `Page`. Promises, events and objects stay in the script source. Rust has one host function, `host(op, ...)`.
- Face keys for the script: a rule face is its number in the set. A script face is `!id` (negative). Script faces sit after the rule faces in the set.
- A new rule set rebuilds the set: rule faces first, script faces and their members again, states and tables carried. A rule set with the same faces changes nothing (test `a_new_sheet_with_the_same_faces_loads_nothing_again`).
- `Page` wakes the script with `Task::Fonts` (at most one queued). The script wake function is a `Persistent` set by the op `onwake`.
- `Page` makes frames while the link owes one (`watch`, `attached`, and `laid` not yet the version). `ready` waits for that frame.
- A layout that a script forces (`offsetWidth`) passes its font requests to the link (`Dom::fonts_asked`). A face starts to load there.

## Order of events and promises (Chrome 159)

Probe pages and runner: `~/.cache/d5/site`, `chrome.sh` (headless, virtual time). Bare matches all rows below (test `the_events_and_ready_come_in_the_order_of_chrome`).

| Case | Chrome 159 |
| --- | --- |
| first `status` | `loaded`. A rule face is `unloaded` until text or `load()` asks. |
| a face starts to load | `status` is `loading` at once. `loading` fires later, with no faces. `ready` read now is a new pending promise. |
| end of a batch | the promises of the faces settle, then `loadingdone` (faces that loaded), then `loadingerror` (faces that failed), then `ready` resolves |
| only failures | `loadingdone` still fires, with no faces |
| timing | `ready`, `loadingdone` and `loadingerror` come only after the document `load` event. A page with no font resolves `ready` after `load`. |
| `loadingdone` handler | sees the new width of the text |
| `new FontFace('B', buffer)` | `status` `loaded` at once. Bad bytes: `error`, `loaded` rejects `SyntaxError`. |
| failed URL | `NetworkError`, status `error` |
| bad `src` or descriptor in the constructor | status `error`, `SyntaxError` |
| `add(ruleFace)` in its own set | no-op, returns the set |
| `delete(ruleFace)`, `clear()` | `false`; rule faces stay |
| `check('bogus')`, `load('bad')` | `SyntaxError` |
| `check` for an unknown family | `true` |

## Results

Machine: archMachine, one run each unless noted.

- Tests: 19 new tests in `fonts_api_tests.rs`, 8 in `css/src/font_api_tests.rs`. By hand: `fonts`, `page_`, `browser_click_layout`, `browser_fonts` of `bare` pass (with `RUST_MIN_STACK=67108864`). `t` passes.
- WPT `css/css-font-loading/*` (52 files, 41 run): before 6 PASS, 30 FAIL. After 20 PASS, 16 FAIL. Gained 14, lost 0. The test262 baseline is not changed.
- Cost rows (`cost_matrix.sh -g 'bare-stress run'`, 180 rows, against `7cd6d57b`, `crates/layout/src/web.rs` changed): mean +0.002% (glibc). Largest row `table-colspan-chain 1000` +0.10%. No row over +0.5%. Jemalloc runs were not needed. `perf_event_paranoid` was set to 1 for the run and put back to 4.
- Layout change: only two cold methods on `layout::web::Registry` (`faces`, `edit`). `font.rs`, `text.rs` and `inline.rs` are not changed.

## Deviations from the brief

- `add(ruleFace)` in its own set does not throw. Chrome and the spec do nothing. It throws `InvalidModificationError` only for a rule face of another document.
- The `loading` event has no faces, as in Chrome.
- The first tests of the `css` part were written together with the code, so I did not see them fail first. The `bare` tests were written before the code. The stale-rules bug (`fonts.load` after a removed `<style>`) has a test that failed before its fix.

## Found in review

Each has a test that failed before the fix.

- A change of the set that moved no version (`new FontFace()`, a face that starts to load) made the chains again. A kept display list holds chain numbers, so a repaint drew the text with the built-in face. `Registry::edit` now makes the chains again only when the version moves.
- A loaded face got the status `error` when its rule went away. It stays `loaded`.
- `ready` and `load()` never settled in a child frame after a driver read the frame, because its wrapper said that it had a loader. A face with a URL now fails there at once, and `ready` resolves.
- A real page could stop with a panic: an error of the cascade reached `unreachable!` in the `epoch` call. linear.app, react.dev, vercel.com and github.com stopped. The error now goes to the script.
- A script that ran before the first tick of the loader got `NetworkError` for each `load()`. The session now says that it has a loader before the first script runs.
- `new FontFace(...).load()` never settled on a page that did not read `document.fonts`.
- A face outside the set moved the status and the events of the set. Chrome 159 does not do that.

WPT `css/css-font-loading/*` after the review: 22 PASS, 14 FAIL (6 PASS before this branch). linear.app, react.dev, vercel.com and github.com load and draw.

## Limits (known)

- A descriptor set on a rule face validates but does not change the face.
- `variant`, `featureSettings` and `variationSettings` are stored as text only.
- The `font` shorthand of `check` and `load` has no `font-stretch` word.
- The descriptors of a rule face read as empty text after its rule goes.
- The sets of child frames and of other documents are script only (no loader).
- Script faces keep their slot and bytes until the page ends. `MAX_FACES` (4096) and `BUDGET` cap them.
- Without a `Page` (a `Browser` alone), a URL face fails at once, and `ready` waits for a `load` event that never comes.
- `local()` and system fonts are not part of this work.

## Not tested

Windows. A real long page with many faces. Memory of a page that adds many script faces. Child frames. The `loading` batch with more than `INFLIGHT` downloads at once, apart from the existing loader tests.
