# M5: WebM blocks with no duration

Tracker: [daily-browser.md](../daily-browser.md), M5.

## Change

YouTube's Opus WebM has no `DefaultDuration`, and its `SimpleBlock`s have no duration. Each audio frame had a duration of 0. `SourceBuffer.buffered` then gave one range per frame (951 ranges for 19 s), and the video element stayed at `HAVE_METADATA`.

The WebM parser now gives a block with no duration the time to the next block of its track. The last block of a push takes the time since the block before it.

## Tests

`crates/media/src/webm_duration_tests.rs` (2 tests). The fixture has its `DefaultDuration` elements renamed. Both tests failed before the change. `t` passes.

## Cost rows

None. No row runs `bare-media` WebM parsing.
