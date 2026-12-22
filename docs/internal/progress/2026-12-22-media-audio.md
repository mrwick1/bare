# M5 step 3: audio decode and the PulseAudio output

Design: [design-media.md](../design-media.md), parts 1 and 3. Tracker: [daily-browser.md](../daily-browser.md), M5.

## Change

- `AudioDecoder` in `bare-media`: AAC and Opus to interleaved `f32` stereo at 48 kHz, through `libswresample.so.7`. The resampler is made again when the input format, rate or channel count changes.
- `AudioOut`: `libpulse-simple.so.0` opened at run time. `open`, `write` (blocks), `latency`, `flush`. On this machine PipeWire 1.6.11 serves it through `pipewire-pulse`.
- FFmpeg prints only errors (`av_log_set_level(AV_LOG_ERROR)`). Before, the Opus decoder printed a warning per stream.
- Nothing in the browser calls the crate yet.

## Tests

`crates/media/src/audio_decode_tests.rs`:

- 0.2 s of a 440 Hz sine as AAC (ADTS, 44.1 kHz) and as Opus (Ogg) decodes to 8,000 to 12,000 stereo frames at 48 kHz, not silent.
- `AudioOut` opens a stream and takes 20 ms of silence when a sound server runs. It skips when none runs.

The tests did not build before the change. `t` passes.

## Not tested

The sandbox: libpulse reads `~/.config/pulse/cookie`, which the window sandbox closes. The real-window check of M5 tests it.

## Cost

No browser code calls the crate. No cost row covers it.
