# Design: `element.animate()` that plays

Status: accepted by the owner (2026-12-30). Step 1 is built (`progress/2026-12-30-web-animations.md`). Step 2 is built (`progress/2026-12-30-css-get-animations.md`).

## 1. Problem

`element.animate()` shows nothing in Bare. The animation ends after one zero-delay timer, and the element jumps to its last state. An agent that uses Bare to check a page sees motion that no user sees.

Measured on 2026-12-30, main `9ce4309e2`, 54 test animations, each frame compared with Chrome (limit 2 px):

| Case | Result |
|---|---|
| All 54 cases | 35 move as in Chrome |
| 3 direct calls of `animate()` (`w1` to `w3`) | 0 of 3 |
| 4 pages with the library Motion (`a3`, `a4`, `a8`, `b7`) | 0 of 4. All 4 match when `animate` is taken away from Chrome |

The other 12 differences have other causes. This design does not fix them.

`getAnimations()` gives an empty list. A page that waits for `Promise.all(el.getAnimations().map(a => a.finished))` goes on at once.

## 2. What Bare has now

- `browser_motion.rs` starts and ends CSS transitions and animations. Each event is a task on the scheduler clock (`Task::Motion`), so the virtual clock moves it.
- `browser_motion_draw.rs` finds the value at a moment. It mixes the computed text of two steps (`bare_css::mix`) and gives the text to the document (`Document::set_animated`). The cascade, the layout and the paint see a normal style.
- A value is found only when something looks at the page, at most once in 16 ms. An animation that nobody looks at costs nothing.
- `shims/animation.js` has the `Animation` object. It loads at the first read of `animate`, `Animation` or `getAnimations`.

So the engine can already draw this motion. `animate()` is not connected to it.

## 3. Options

### A. JavaScript that writes the `style` attribute in each frame

The shim runs `requestAnimationFrame` and writes styles.

- Cost: one script run and one style write for each animation in each frame, also when nobody looks: O(animations x frames).
- The page sees the values in its `style` attribute, and a `MutationObserver` runs for each frame. Chrome shows neither.

Not chosen.

### B. JavaScript keeps the time, the engine makes the picture

The shim keeps the state of the standard: start time, hold time, rate, play state, promises. The engine gets a copy: the element, the steps, the timing, and one line of time (`start` and `rate`, or `hold`). The engine makes the value on demand, as for CSS.

- Cost: one call for each `play`, `pause`, `seek` or `cancel`, and one task for the end. No work for a frame that nobody looks at.
- Memory: one entry for each animation that shows something or waits for its end. An animation that is idle has no entry, so the garbage collector takes it as any other object.

### C. One core for CSS and script animations

Chrome, Firefox and Servo do this: a CSS transition is an `Animation` object with other rules for its start.

- It is the cleanest model, and `getAnimations()` follows from it.
- It rewrites 1,000 lines that work now. The rules for events, for the settle test and for the order of many starts have golden tests.
- It gives no picture that B does not give.

**Choice: B.** It uses the draw code as it is. The time line of B (`start`, `hold`, `rate`) is the one that C needs, so C stays open.

## 4. Design

### 4.1 The engine side

- `Kind::Script` is a third kind of `Live`, with `rate`, `hold`, `iteration_start`, `end_delay`, a fractional count and the easing of the whole effect.
- `Live::place` finds the local time as `hold`, or `(now - start) * rate`. The rest is the code of a CSS animation.
- One native function `wa(op, ...)` for the shim: `set` (make or change an entry), `drop`, `commit` (the values now, for `commitStyles`).
- The end is `Task::Motion(id, END)`. It is due at `start + end / rate`. It calls the shim, which settles `finished` and sends `finish`. A change of the time line makes the old task stale, as for a paused CSS animation.

### 4.2 The steps

- The shim reads both forms (`[{...}, {...}]` and `{opacity: [0, 1]}`), with `offset`, `easing` and `composite`. It throws the `TypeError` of the standard for a bad one.
- The engine styles the steps at the first look, not at the call. All animations that start between two looks share one working cascade (`compute_kept`), so N starts cost one cascade and not N.
- A step that is left out is the value of the element at that look.

Risk: one cascade of the whole page for each group of starts is O(elements). A page that starts one animation for each pointer move pays it each time. CSS animations pay the same now. The PR measures it with 5,000 elements. If one start costs more than a restyle of the element and 1 M instructions, steps that need nothing from the page (`px`, numbers, colors, transforms without `em` or `var()`) are read alone, with no cascade.

### 4.3 The order

- Transitions, then CSS animations, then script animations. In a class, the later one wins.
- An `!important` rule wins over a script animation. A script animation wins over a transition of the same property, so the transition does not write that property.
- `composite: 'add'` adds to the value of the element, as `animation-composition` does now.
- A finished animation with `fill` that a later finished one covers in all its properties is removed, with a `remove` event. Without this rule, a page that calls `animate()` for each hover grows without a limit.

### 4.4 The JavaScript side

- `Animation`: `currentTime`, `startTime`, `playbackRate`, `playState`, `pending`, `ready`, `finished`, `play`, `pause`, `reverse`, `finish`, `cancel`, `updatePlaybackRate`, `commitStyles`, `persist`, and the events `finish`, `cancel` and `remove`.
- `KeyframeEffect`: `target`, `getKeyframes`, `setKeyframes`, `getTiming`, `getComputedTiming`, `updateTiming`.
- `document.timeline.currentTime`.
- `getAnimations()` gives the script animations (step 1), then the CSS ones too (step 2).

### 4.5 The agent

A finite animation now takes its real time. The settle rule waits for the end of a CSS transition today, and it treats `animate()` in the same way. An animation with no end does not hold it. So `act` can take longer on a page that uses `animate()`: the time of the animation. This is the time that the page needs in Chrome too.

## 5. Not in scope

- Animations on pseudo-elements. The call works, the time runs and the events fire, but there is no picture. CSS animations have the same gap.
- `ScrollTimeline`, `ViewTimeline` and `iterationComposite: 'accumulate'`.
- The clock for agents (pause the page and step the time). It is a separate change, after this one.

## 6. Steps

1. `animate()`, `Animation`, `KeyframeEffect`, `document.timeline`. One PR.
2. CSS transitions and animations in `getAnimations()`, with `finished`, `cancel`, `pause` and `currentTime`. One PR.

## 7. Checks

| Check | Pass |
|---|---|
| The 54 animations against Chrome | `w1` to `w3`, `a3`, `a4`, `a8` and `b7` match. None of the ones that match now is lost |
| web-platform-tests, `web-animations/` (new in `tools/wpt/setup.sh`) | Count before and after. No fixed goal: many tests need parts that are out of scope |
| Cost rows of the style and load groups | Within the +0.5% rule. A page without `animate` loads no shim and makes no entry |
| New row: 1,000 elements start `animate()` together, 10 looks | The number of cascades does not grow with the number of animations |
| New row: 10,000 `animate()` calls with `fill: 'forwards'` on one element | Memory stays level |
| The 8 bug tasks, Opus with only Bare | At least as many fixed as with Chrome (23 of 24) |

A page that calls `animate()` pays 5.3 M instructions more for the longer shim source, once (measured).
