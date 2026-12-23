# M5 step 6b, part 2: the JavaScript `SourceBuffer`

Tracker: [daily-browser.md](../daily-browser.md), M5. Design: [design-media.md](../design-media.md), step 6.

## Change

- `browser_mse_buffer.rs`: `SourceBuffer` over `bare_media::source::SourceBuf`. `ms.addSourceBuffer(type)`, `ms.removeSourceBuffer(sb)`. `mode`, `updating`, `buffered`, `timestampOffset`, `appendWindowStart`, `appendWindowEnd`, `appendBuffer`, `abort`, `remove`, `changeType`, and the five event handlers.
- `appendBuffer` copies the bytes and queues a task. The task fires `updatestart`, runs the parser, then fires `update` and `updateend`. A parse error fires `error` and `updateend`, then ends the stream.
- A full buffer frees the oldest groups before the play position. If that is not enough, `appendBuffer` throws `QuotaExceededError`. Limits: 150 MiB with video, 12 MiB for audio only (as Chrome).
- `TimeRanges` can now hold ranges. Before, every `TimeRanges` was empty.
- `MediaSource`: `duration` and `endOfStream` throw while a buffer updates. An append or a remove opens an `ended` source again.
- The `SourceBuffer` global is a lazy accessor, made with `MediaSource`.
- Not here: `sourceBuffers`, `activeSourceBuffers`, the element `buffered`, playback (step 7).

## Tests

`browser_mse_buffer_tests.rs` (5 tests): the checks of `addSourceBuffer`, an append that fills `buffered`, `remove` and `timestampOffset`, a bad segment, `abort`. They failed before the change. `t` passes.

## Cost rows

Machine: archMachine. Base: `origin/main` 9064211f. Rows: `browser_load|handler_load` (18 rows), `tools/js/cost_matrix.sh -j4 -a`, 3 runs per row (minimum), glibc. All rows are within the rule: largest `browser_load canvasidle 1` +0.053%, mean -0.002%.
