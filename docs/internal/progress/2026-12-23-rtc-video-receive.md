# 2026-12-23: Bare decodes and paints call video

## Problem

After #1410, Bare sent camera video, but a `<video>` with a call stream painted nothing. Remote video packets were dropped, and the local preview had no picture. `videoWidth` of a remote video was 0.

## Fix

- `bare-rtc`: each remote video track gets a `Remote`. Its RTP packets are depacketized (`H264Packet`) into access units. The packet with the marker bit sends the unit to a live H.264 decoder. Each decoded picture goes to `Pictures` under the key `"<connection id>:<mid>"`. The decoder is made at the first packet. A PLI goes out when a video starts and when a unit does not decode.
- `bare-rtc`: the camera thread also puts a 320x180 picture under the key `camera` (the local preview).
- `bare-media`: `VideoDecoder::live` decodes on one thread with `AV_CODEC_FLAG_LOW_DELAY`. Each frame comes out at once. With frame threads, the decoder held frames back. `receive((0, 0))` gives a frame at its own size. `H264Encoder::preview` scales the last frame to BGRA.
- Native ops: `rtc(11, element, key)` makes a `<video>` show the picture with this key. `rtc(12, key)` gives the size of that picture. `Browser::media_frames` paints each new picture with the same path as a played video.
- Shim: `srcObject` sends the key of its video track (`camera`, or the connection and `mid` of a remote track). `videoWidth` and `videoHeight` of a remote video come from its newest picture.

## Tests

- New: `crates/rtc/src/video_receive_tests.rs`. RTP packets of one encoded red frame (FU-A fragments) become one red 64x48 picture under the key of the video. The first frame asks for a key frame. The test failed before `VideoDecoder::live`: the decoder gave no picture.
- `t` passes.
- Live on arjun-e16: a local page connected two `RTCPeerConnection`s. Connection A sent the camera track (`BARE_CAMERA=/dev/video0`, v4l2loopback fed by `ffmpeg testsrc`). Connection B showed its track in a `<video>`. The screenshot showed the test pattern in the preview and in the remote video. `videoWidth` x `videoHeight` was 640x360.

## Not tested

- A Teams meeting with a second person. Bare cannot start a meeting: the Teams calendar (Outlook iframe) stays blank in Bare (reported separately).
- Teams simulcast and the SFU video subscription.
- Packet loss: a lost packet breaks a unit, and the PLI asks for a key frame. No NACK.

## Cost

Not measured. The change runs only in WebRTC calls with video.
