# M5 step 7b: the media element plays a `MediaSource`

Tracker: [daily-browser.md](../daily-browser.md), M5. Design: [design-media.md](../design-media.md), part 4.

## Change

A media element with an attached `MediaSource` now plays. Before, `readyState` stayed 0 and nothing played.

- When every `SourceBuffer` has its init segment, the element makes a `bare_media::player::Player`. `readyState` is `HAVE_METADATA`. `durationchange`, `resize` and `loadedmetadata` fire. `videoWidth` and `videoHeight` come from the video track.
- `readyState` is `HAVE_ENOUGH_DATA` while the buffered ranges hold the play position, or start less than 0.5 s after it. `loadeddata`, `canplay` and `canplaythrough` fire. When the element is not paused, `playing` fires and the promises of `play()` resolve.
- When the data at the play position ends while it plays, `readyState` goes back and `waiting` fires.
- `play()` and `pause()` start and stop the player. `currentTime` reads the player clock while it plays. Setting it seeks: `seeking`, `timeupdate` and `seeked` fire.
- While it plays, a task every 250 ms fires `timeupdate`. At the end of an ended stream, `pause` and `ended` fire.
- `duration` is the `MediaSource` duration. `buffered` is the ranges that every `SourceBuffer` has.
- `volume` and `muted` set the gain of the player.
- `MEDIA_SOUND` sends the sound to the sound server. Only the window turns it on. Tests and the headless drivers make no sound.

The frames are not painted yet. That is step 8.

## Tests

`crates/bare/src/browser_media_play_tests.rs` (3 tests): the load events and the state after an append, play and pause, and the end of the stream. They failed before the change (`readyState` 0). `t` passes.

## Cost rows

`platform_load|browser_load`, 22 rows: mean -0.001% (glibc). No row is over the rule.
