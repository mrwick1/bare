# M5 step 6a: `MediaSource`

Tracker: [daily-browser.md](../daily-browser.md), M5. Design: [design-media.md](../design-media.md), step 6.

## Change

- `bare_media::mime`: parses a MIME type with codecs (`video/webm; codecs="vp9"`). It gives the container and the codecs, or nothing for an unknown type.
- `browser_mse.rs`: the `MediaSource` global (lazy accessor). The object is an event target. It has `readyState`, `duration`, `endOfStream()`, the handlers `onsourceopen`, `onsourceended` and `onsourceclose`, and the static `isTypeSupported`. `isTypeSupported` is true only when the type parses and FFmpeg 9 loads.
- `URL.createObjectURL` takes a `MediaSource`. Readers of Blob bytes find no Blob under such a URL, so a fetch of it fails.
- The media element: after `loadstart`, a `MediaSource` URL attaches the object. The state is `open` and a task fires `sourceopen`. The element stays at `networkState` 2 and does not fail. A new load detaches the object: `closed`, `duration` NaN, a task fires `sourceclose`.
- New scheduler task `Task::Mse` (roots its object) and owner `Owner::Mse` (forgets the entry).
- Not here (step 6b): `SourceBuffer`, `addSourceBuffer`, `sourceBuffers`.

## Tests

`browser_mse_source_tests.rs` (5 tests): a new object, `isTypeSupported`, the attachment, `duration` and `endOfStream`, the detach. `crates/media/src/mime_tests.rs`. They failed before the change. `t` passes.

## Cost rows

Machine: archMachine. Base: `origin/main` 582ea5d1. Rows: `browser_load|handler_load` (18 rows), `tools/js/cost_matrix.sh -j4 -a`, 3 runs per row (minimum), glibc. All rows are within the rule: largest `browser_load svg 1` +0.163%, mean +0.037%. jemalloc was not run: no row was over +0.5% under glibc.

The bare binary now links bare-media. FFmpeg loads only on the first `isTypeSupported` call or decode, so idle RSS does not change (hypothesis: not measured in a window).
