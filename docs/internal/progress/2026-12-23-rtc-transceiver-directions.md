# RTC transceivers with any direction and kind (2026-12-23)

## Problem

The Teams test call adds transceivers with `direction: "inactive"`, and video transceivers. `bare-rtc` failed both. `add_transceiver_from_kind` of `rtc` accepts only `recvonly`. The media engine had no video codec, so a video transceiver failed with "unsupported codec type".

## Change

- The media engine registers VP8 (payload type 96) for video. Bare sends and decodes no video. The codec only lets a page negotiate video m-lines.
- A transceiver without send is added as `recvonly`, then set to its real direction.
- `send_rtp` uses the first sender with the Opus codec, not the first sender.

## Tests

`crates/rtc/tests/rtc_transceiver_direction_tests.rs`: 7 kind and direction pairs. The offer has the m-lines and directions in order. It failed before the change. `rtc_loopback_tests` (3) and `browser_webrtc_tests` (2) pass.

## Not done

- No video is sent or received.
- No cost rows run. The change is only on the WebRTC path behind `BARE_WEBRTC=1`.
