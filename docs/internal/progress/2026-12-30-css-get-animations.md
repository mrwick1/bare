# The CSS transitions and animations in `getAnimations()`

`getAnimations()` gave only the animations of `element.animate()`. A page that waits for `Promise.all(el.getAnimations().map(a => a.finished))` before it removes a
closed panel did not wait, and no script could pause or restart a CSS animation.

Now the list has `CSSTransition` and `CSSAnimation` objects, in the order of the standard. A script can read, pause, seek, play, reverse, finish and cancel them, and
wait for `finished`. The CSS events follow what the script does.

## Design

- The entry stays in the engine (`browser_motion_list.rs`). It has the start, the pause and a new rate. The object asks for the time at each use, so a change of the
  page shows at once, and it gives the engine a new time line after a change of the script.
- The object is made at the first `getAnimations()` that gives it. The engine tells the script about an end or a cancel only when the entry has an object.
- `shims/css_animation.js` loads only when a page has a CSS animation to give, or reads one of the two names. In one file with `shims/animation.js`, a page that uses only
  `animate()` paid up to 2.5% more.
- When a script changes the effect of a CSS animation, `shims/animation.js` shows it from then on. It still ends when the element drops the name.
- The constructor of `Animation` no longer makes an update that shows nothing.

## Numbers

Machine: archmachine (16 threads). Base `409633abe`.

- 8 new tests (`browser_motion_list_tests.rs`). The expected order of promise, CSS event and `finish` event comes from Chrome 159.
- WPT `css-animations`, `css-transitions` and `web-animations` (466 files, one run): subtests that pass 4,547 to 5,423 of 6,937, files that pass 120 to 148. No file is worse.
- 30 cost rows (`animate_load`, `style_load`, `handler_load`, `web_apis_load`, `platform_load`), user instructions, minimum of 3 runs, glibc: mean -0.158%, no row over the
  rule. `animate_load together` -2.993%, `forwards` -2.180%, `one` +0.347%.
- 54 test animations against Chrome: 44 match, as before.

## Gaps

- No pseudo-element. An animation name that is twice in the list gives one object.
- `pending` is always `false`, and `timeline = null` does not cancel.
- No CSS event after a script changes the effect, for a seek to before the start, or for an iteration that runs backwards.
- A running CSS animation does not follow a later change of `animation-duration` (older than this change).
- A transition does not start when the page had no motion at all before, and one script sets both `style.transition` and the new value (older than this change).

Not tested: the full test suite, the full cost matrix, the whole-browser load journeys, and a real site.
