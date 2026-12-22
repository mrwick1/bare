# M5 step 5: the WebM parser

Design: [design-media.md](../design-media.md), part 2. Tracker: [daily-browser.md](../daily-browser.md), M5.

## Change

`bare_media::webm::Parser` reads the WebM byte stream of MSE in chunks of any size. It gives the same events as the MP4 parser.

- `Segment` and `Cluster` are open containers, so a live stream with unknown sizes works. The parser holds at most one element in its buffer, not a whole cluster.
- `Tracks` gives `Event::Init`: H.264, VP9, AV1, AAC and Opus, with `CodecPrivate` as the decoder configuration.
- `SimpleBlock` and `BlockGroup` give samples. The time is the cluster `Timecode` plus the block offset, scaled by `TimecodeScale`, in microseconds. The duration is `BlockDuration` or the track `DefaultDuration`. A `BlockGroup` with a `ReferenceBlock` is not a key frame.
- An element larger than 32 MiB is refused at once. Laced blocks are an error.

## Tests

`crates/media/src/webm_tests.rs` with `tools/fixtures/media/red-sine.webm` (VP9 and Opus, 1 s, 3 clusters):

- The tracks, 10 video samples 100 ms apart with key frames at 0 and 5, and 51 audio samples.
- 7-byte chunks, and a copy with unknown Segment and Cluster sizes, give the same samples.
- The first video and audio samples decode.
- Cut and changed copies do not panic. A 1 GiB `Tracks` element is an error.

The first run found a shift overflow in the integer reader for 8-byte sizes. `t` passes.

## Cost

No browser code calls the parser yet. No cost row covers it.
