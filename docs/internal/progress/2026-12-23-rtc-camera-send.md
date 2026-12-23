# 2026-12-23: Bare sends camera video in a Teams call

## Problem

A Teams call had no video. Teams answered every video section with port 0, because Bare offered only VP8. The Teams test call showed "Camera: None found".

## Cause

- Teams takes H.264 only. Bare registered no H.264 codec.
- `getUserMedia({video})` gave `NotFoundError`, and `enumerateDevices` listed no camera.
- `video.srcObject = stream` threw a `TypeError`. Teams then marked the camera "Didn't work" and turned the video sender off.

## Fix

- `bare-media`: a new `H264Encoder` decodes an MJPEG frame and encodes it to H.264 with the system FFmpeg (libopenh264, else libx264). The first frame and each forced frame are key frames.
- `bare-rtc`: a new `camera` module reads 640x360 MJPEG at 15 frames a second from V4L2 (Linux only) on its own thread and encodes it. `BARE_CAMERA` names the device. Else Bare takes the first capture device that is not a v4l2loopback device.
- `bare-rtc`: Bare offers H.264 (payload type 102, packetization mode 1). `Cmd::Camera` marks the senders that carry the camera track. The call thread cuts each frame into RTP packets of at most 1200 bytes with the payload type of the answer. A PLI or a FIR asks for a key frame. Remote video packets do not go to the Opus decoder.
- Native ops: `rtc(9)` marks a camera sender. `rtc(10)` gives the camera name or the reason for no camera. `permissions.query({name: "camera"})` gives "granted" when WebRTC is on and a camera exists.
- Shim: the video capabilities name H.264 and VP8. `getUserMedia({video})` gives a camera track. `enumerateDevices` lists the camera. `srcObject` takes a `MediaStream`. The element then gives the camera size and plays. It paints no frame yet.

## Tests

- New: `crates/media/src/encode_h264_tests.rs`. A JPEG becomes a key frame with SPS, PPS and IDR, and the decoder gives the red pixel back.
- New: `crates/bare/src/browser_webrtc_video_tests.rs`. The offer and `getCapabilities("video")` name H.264. A video element takes a `MediaStream`. Before the change, the first test gave no codec and the second gave `TypeError`.
- `t` passes.
- Live on arjun-e16, Teams test call, with `BARE_CAMERA=/dev/video0` (v4l2loopback fed by `ffmpeg testsrc` as MJPEG):
  - The answer accepts H.264 (payload type 107) on all video sections.
  - The result page shows "Camera - OBS Virtual Camera: Connected" (before: "None found", then "Didn't work").
  - A capture of outgoing UDP showed about 270 packets of more than 600 bytes every 10 s while the call was live (about 220 kbit/s), from Bare's call socket to the Teams relay on port 3478. Before and after the call there were none.

## Not tested

- The integrated camera of arjun-e16. Only the loopback device was used.
- A call where a second person sees the video.
- Remote video: Bare does not decode or paint it. The local preview paints no frame.
- Simulcast: Teams asks for three layers. Bare sends one.

## Cost

Not measured. The change runs only in WebRTC calls with a camera.
