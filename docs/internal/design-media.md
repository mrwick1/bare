# Design: audio and video (M5)

Tracker: [daily-browser.md](daily-browser.md), M5. Owner's choice (2026-12-22): decode with the FFmpeg of the system, loaded at run time.

## Goal and check

A YouTube video plays 60 s with sound, and seek works. Record CPU and RSS against Chrome on the same video.

## Facts (2026-12-22, archMachine)

- `browser_media.rs` is a stub: every source fails with `MEDIA_ERR_SRC_NOT_SUPPORTED`, `canPlayType()` gives `""`. There is no `MediaSource`.
- A YouTube watch page in Bare makes `#movie_player` and one `<video>`. `MediaSource` is `undefined`. Two script errors come from `webcomponents-sd.js` ("Cannot read properties of undefined (reading 'prototype')") and `ShadyDOM.patch is not a function`.
- FFmpeg n9.0.2: `libavcodec.so.63`, `libavutil.so.61`, `libswscale.so.10`, `libswresample.so.7`, `libavformat.so.63`.
- Audio server: "PulseAudio (on PipeWire 1.6.11)". `libpulse-simple.so.0` is present.
- The window damages and commits the whole buffer at each frame (`crates/window/src/wayland.rs`).

## Parts

### 1. Decode: FFmpeg by `dlopen`

The binary does not link FFmpeg. At the first media use, Bare opens `libavcodec.so.63`, `libavutil.so.61`, `libswscale.so.10` and `libswresample.so.7` with `dlopen` and reads the functions it needs with `dlsym`. With no FFmpeg, or another major version, `canPlayType()` gives `""` and `isTypeSupported()` gives `false`, as now.

- Data structures: `AVCodecContext`, `AVPacket` and `AVFrame` are reached by a small `#[repr(C)]` prefix of the fields that Bare reads (`data`, `linesize`, `width`, `height`, `format`, `pts`, `nb_samples`). The prefix is pinned to the major version. The open checks `avcodec_version() >> 16 == 63`.
- Video: `avcodec_send_packet` / `avcodec_receive_frame`, then `sws_scale` from YUV to BGRA at the display size, not the coded size. A 1080p stream in a 854x480 box is scaled once, to 854x480.
- Audio: the same loop, then `swr_convert` to interleaved `f32` at the output rate.
- Codecs: H.264, VP9, AV1 (`libdav1d` inside FFmpeg), AAC, Opus.

Other designs:

- Rust decoders (dav1d bindings, libvpx, openh264). Rejected by the owner: codec code in the binary, licences, size.
- Link FFmpeg at build time (`ffmpeg-sys`). Rejected: Bare would not start on a machine with no FFmpeg.

Memory: nothing is mapped before the first media element plays. Idle RSS does not change.

### 2. Demux: own parsers for MSE

MSE gives the page's bytes in segments: fragmented MP4 (ISO BMFF) and WebM. Chrome and Firefox parse them with their own stream parsers (Chrome `MP4StreamParser`, `WebMStreamParser`). The MSE "coded frame processing" needs each frame with its PTS, DTS, duration and key flag, and the codec configuration of each init segment.

- fMP4: `ftyp`, `moov` (`trak`, `stsd` with `avcC`, `vpcC`, `av1C`, `esds`, `dOps`), `moof` (`tfhd`, `tfdt`, `trun`), `mdat`.
- WebM: EBML header, `Segment`, `Tracks` (`CodecPrivate`), `Cluster` (`Timecode`, `SimpleBlock`, `BlockGroup`). Unknown sizes in live streams are allowed.
- Output: `Frame { track, pts, dts, dur, key, bytes: Range<usize> }` into the byte store of the `SourceBuffer`. No copy of the frame bytes.

Other design: libavformat with a custom `AVIOContext` over the appended bytes. Rejected: MSE needs frame-level control (`remove`, `timestampOffset`, append windows, `abort`), and a stream demuxer reads ahead and blocks.

Progressive `src` (a plain `.mp4` or `.webm` URL) comes later, with libavformat over HTTP range requests. YouTube does not need it.

### 3. Audio out: PulseAudio simple API on PipeWire

One audio thread per playing element opens `pa_simple_new` (`f32` stereo, 48 kHz) and writes with `pa_simple_write`. `pa_simple_get_latency` gives the delay to the speaker. The audio clock is `samples written / rate - latency`. PipeWire serves the call through `pipewire-pulse`.

Other design: the native `pw_stream` API. Its pod builder is inline C in the headers and has to be written again in Rust. It is a later step if the PulseAudio path costs too much.

Sandbox (to verify): the socket `$XDG_RUNTIME_DIR/pulse/native` is in a read path. libpulse reads `~/.config/pulse/cookie`, which is closed. Hypothesis: pipewire-pulse does not need the cookie, and libpulse goes on without it. Autospawn would need `execve`, which seccomp denies; the server already runs, so no spawn is tried.

### 4. Playback

- Per element, one decode thread: it takes coded frames from the `SourceBuffer` queues, decodes them, and keeps at most 4 video frames and 0.5 s of audio ready.
- The clock is the audio clock. With no audio track it is the monotonic clock from `play()`.
- The page thread runs the HTML media element steps on each animation frame: `currentTime`, `readyState` (`HAVE_METADATA` after the init segment, `HAVE_FUTURE_DATA` when frames are ready past the current time), `timeupdate` every 250 ms, `waiting`, `playing`, `ended`.
- Seek: set `seeking`, flush the decoder, start at the last key frame at or before the target, drop frames before it, then `seeked`.

### 5. Paint

A video box paints as an image item that points at the newest frame (BGRA, display size). When only a new video frame is due, the shell paints again only the video rectangle: it clips the display list to that rectangle, so the overlays (YouTube controls) stay on top. It damages only that rectangle. A full paint happens when the page changes.

Cost hypothesis: at 854x480, one frame is 1.6 MB of BGRA. The scale and the copy cost less than the decode. To measure in step 8.

## Steps (one PR each, about 300 lines or fewer)

1. This design.
2. `bare-media` crate: `dlopen` of FFmpeg, video decode to BGRA. Test: decode the first frames of small H.264, VP9 and AV1 fixtures that the `ffmpeg` CLI made.
3. Audio decode (AAC, Opus) to `f32`, and the PulseAudio output.
4. fMP4 parser.
5. WebM parser.
6. `MediaSource`, `SourceBuffer`, `URL.createObjectURL(MediaSource)`, `isTypeSupported`, `canPlayType`.
7. Playback: the decode thread, the clock, `readyState` and the events.
8. Video paint with the clipped repaint.
9. Seek.
10. The YouTube script errors, if they stop playback.
11. Real-window check on YouTube: 60 s with sound, seek. CPU and RSS against Chrome.

## Risks

- YouTube needs more of the platform than MSE (for example `webcomponents-sd.js` fails now). Step 10 finds out.
- The struct prefixes are tied to FFmpeg 9. A new major version turns media off until the prefixes are checked.
- The full paint of a large page at 30 frames per second costs too much without the clipped repaint (step 8).
