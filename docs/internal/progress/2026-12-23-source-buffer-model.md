# M5 step 6b, part 1: the `SourceBuffer` model

Tracker: [daily-browser.md](../daily-browser.md), M5. Design: [design-media.md](../design-media.md), step 6.

## Change

`bare_media::source::SourceBuf`: the "coded frame processing" of Media Source Extensions, with no JavaScript.

- `append(bytes)` runs the fMP4 or WebM parser. The frames go into one store per track, in decode order. A frame keeps its bytes in a shared chunk (one per fragment), with no copy.
- `offset` (`timestampOffset`) moves each frame. `window` (the append window) drops frames outside it.
- After a drop, a gap or a step back in decode time, a `remove`, or a new init segment, a track takes no frame until a key frame.
- A new frame replaces the stored frames that it overlaps, with the frames that depend on them up to the next key frame.
- `sequence` mode puts each media segment after the last one.
- `buffered()` gives the ranges that every track has. Frames closer than two frame durations join.
- `remove(start, end)`, `reset_parser` (for `abort()` and `changeType`), `bytes()`, and `evict(now, need)`: frees the oldest groups before the group that holds the play position.

The JavaScript `SourceBuffer` that uses it is part 2.

## Tests

`crates/media/src/source_tests.rs` (8 tests) on the fMP4 and WebM fixtures. They failed before the change (no module). `t` passes.

## Cost rows

None. No row runs `bare-media`: the `bare` crate does not call the new module yet.
