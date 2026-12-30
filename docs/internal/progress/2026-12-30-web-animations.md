# `element.animate()` plays

Design: `../design-web-animations.md`. Before this change an animation of a script ended after one zero-delay timer and showed nothing. Now it moves, and the engine finds its
value only when something looks at the page, as for a CSS animation.

- `shims/animation.js` keeps the objects, the promises and the time. `browser_motion_script.rs` shows the values and tells the shim about the end.
- `document.timeline` stands still within a frame, as in Chrome. On the virtual clock it is the time of the page.
- `Object.hasOwnProperty.call(Element.prototype, 'animate')` was false until the first read of `animate`, so the library Motion took its path without `animate`. A miss of
  `hasOwn`, `hasOwnProperty` and `getOwnPropertyDescriptor` in Vex now asks the host for a lazy name through the chain.
- A start on a page that did not change looks at its own element only. The first version looked at the whole page twice.

A finite animation now holds the settle test for its real time, as a CSS transition does. So an `act` can take longer on a page that uses `animate()`.

## Numbers

Machine: archmachine (16 threads), other work running. Base `9ce4309e2`. User instructions are the minimum of 3 runs, glibc.

| Check | Before | After |
|---|---:|---:|
| 54 animations equal to Chrome (1 run) | 39 | 44 |
| web-platform-tests `web-animations/`, 167 files: PASS (1 run) | 13 | 52 |
| The same, subtests that pass | 137 of 1,549 | 3,204 of 3,829 |
| 26 cost rows (`style_load`, `handler_load`, `web_apis_load`, `platform_load`) | | mean -0.065%, none over the rule |
| Load of a page that does not read `animate` | 11.284 M | 11.287 M |
| Load of a page that reads `animate` | 14.3 M | 19.6 M |

- Of the 7 cases that call `animate()`, 6 are equal. `a4` differs in the first frame only, where the recording of Chrome shows the state before the start. From the second frame
  the largest difference is 0.005 px.
- `g7` was equal before and differs now in 9 frames by up to 5 px. Its second click comes in the same frame in which the spring ends, and the test clock of Chrome orders the
  two in the other way. Hypothesis: the order in the recording is the cause. Bare now takes the `animate()` path of Motion there, as Chrome does.
- The other 8 differences have other causes (`gsap`, scroll) and did not change.
- The design guessed that the longer shim costs less than 1 M instructions. It costs 5.3 M, once, on a page that uses it.

New example `animate_load` (4 new cost rows):

| Case | Result |
|---|---|
| One start and one look on a page of 5,000 elements | 0.56 M instructions. 8.3 M in the first version. A write of `style.opacity` and a look: 0.13 M |
| 1,000 and 2,000 elements that start together, 10 looks | 326 M and 637 M: linear |
| 1,000 and 10,000 animations with `fill: 'forwards'` on one element | peak 20.3 MB and 22.9 MB |

## Gaps

- `pending` is always false: an animation starts at the call and not at the next frame. Most of the subtests that fail in `timing-model/` need it.
- An animation of a pseudo-element has a time and events, but no picture.
- A value in `em` or `%`, or one from the parent, is read at the first look. It does not follow a later change of the page.
- `getAnimations()` does not give the CSS transitions and animations. That is step 2 of the design.

Not tested: the full test suite, the full cost matrix, the `interp_load` micro rows, Miri, the whole-browser load journeys, and a real site.
