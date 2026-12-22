# M5 step 2: video decode with the system FFmpeg

Design: [design-media.md](../design-media.md), part 1. Tracker: [daily-browser.md](../daily-browser.md), M5.

## Change

- `bare_os::dl::Lib`: `dlopen` and `dlsym` (Linux).
- New crate `bare-media`. `ffmpeg()` opens `libavcodec.so.63`, `libavutil.so.61` and `libswscale.so.10` once, and accepts only major version 63. `VideoDecoder` takes coded frames (`send`), gives BGRA frames scaled to a requested size (`receive`), and has `flush` and `reset`.
- The field offsets of `AVFrame`, `AVPacket` and `AVCodecContext` come from `offsetof` on the n9.0.2 headers.
- The decoder uses at most 4 threads.
- Nothing calls the crate yet.

## Tests

`crates/media/src/video_decode_tests.rs`: solid red 64x48 fixtures in `tools/fixtures/media/` (VP9 and AV1 in IVF, H.264 Annex B), made with the `ffmpeg` CLI. Each decodes to red BGRA. The H.264 frame is also scaled to 32x24. The tests did not build before the change. With no FFmpeg 9, the tests print "skipped" and pass. `t` passes.

## Cost

No browser code calls the crate. No cost row covers it. Idle RSS does not change: FFmpeg is opened only at the first decode.
