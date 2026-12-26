# YouTube: the page fills in

Branch `fix/wheel-event`. Page: `https://www.youtube.com/watch?v=jNQXAC9IVRw`, `bare-drive --profile-mode memory`, profiling build.

Before: the page stayed on its grey placeholders for 45 s. After: title, channel, description, and suggestions are there 4.5 s after the start (one run), with 234 MB of peak RSS.

## Two causes

1. `WheelEvent` did not exist, so the app script stopped with a ReferenceError. `UIEvent` and `WheelEvent` are now made at the first read of one of the names (`shims/uievent.js`). A page that reads neither pays nothing.
2. `String(class {})` gave `[native code]`. YouTube tests this text to know if classes are native. With the wrong answer it calls a class without `new`. A class now gives its source text.

## The text of a class

- A class with a constructor: the stub of the constructor holds the span of the class. No extra memory.
- A class with no constructor: all share two codes. The function has a slot for its context, which these codes never use. The slot holds the place of the `DefaultCtor` instruction, and that instruction names one number with the span. The cost is 8 bytes for each class in the source, and none for each object.
- The functions of the JavaScript shims of Bare print as `[native code]`, as in a browser. Before, those that are not classes gave their source.
- Methods, getters and setters still print as `[native code]`. Not changed here.

## Not done

- The video does not play: Bare has no decoder for it (`canPlayType` of H.264 is empty).
- `resolvedOptions` is missing on one `Intl` object, so the box above the suggestions stays empty.
- The wheel of the window fires no `wheel` event.
- Two tests of `regexp::canon_class_tests` fail on main too (seen on `b3c123f0`). Hypothesis: a newer Unicode table in the Rust library.

## Cost

26 rows (`class|js2_|loader_load|web_apis_load`), this PC, 3 runs for each row (minimum), glibc, base `b3c123f0`. No row is over +0.5%. Largest: `loader_load mixed 1` +0.16%. Mean +0.02%. The counter ran through `sudo` and `setpriv`, which adds about the same 5 M instructions to both sides. test262 was not run.
