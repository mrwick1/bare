# M5 step 10, part 2: `AnimationEvent` and `TransitionEvent`

Tracker: [daily-browser.md](../daily-browser.md), M5.

## Change

The YouTube player threw `ReferenceError: AnimationEvent is not defined`. Bare had no `AnimationEvent` or `TransitionEvent` global.

- New lazy globals `AnimationEvent` and `TransitionEvent`. Their prototypes inherit from `Event.prototype`. A script can construct them with an init dictionary.
- The event has `animationName` (or `propertyName`), `elapsedTime` and `pseudoElement`.
- The CSS animation and transition events (`animationstart`, `animationend`, `transitionend` and the others) now use these interfaces. Before, they were plain `Event` objects with extra own properties.

## Tests

`crates/bare/src/browser_anim_event_tests.rs` (1 test). It failed before the change. `t` passes (53 tests).

## Cost rows

`browser_load|handler_load|style_load`, 26 rows: max +0.042%, mean +0.014% (glibc). No row is over the rule.
