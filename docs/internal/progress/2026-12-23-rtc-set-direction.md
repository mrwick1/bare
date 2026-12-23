# 2026-12-23: a transceiver direction change reaches the call thread

## Problem

A Teams call connected, but no sound went in either direction. Bare opened no microphone and no speaker stream. Teams logged "Updating senders with modalities: {"Audio":false}" and removed the audio sender.

## Cause

Teams adds the audio transceiver as `inactive`. Then it gives the transceiver the microphone track and sets `direction = "sendrecv"`. The shim kept the new direction in JS only. The call thread made the offer with `a=inactive`. The server answered `a=inactive`, so Teams turned the audio off.

## Fix

- `bare-rtc`: `AddTransceiver` always adds a transceiver with a track, then sets the page's direction. A new `Cmd::SetDirection` changes the direction of a transceiver that `AddTransceiver` added.
- The shim sends each changed direction (op 8) before `createOffer` and `createAnswer`. This covers the `direction` setter, `addTrack` and `removeTrack`.

## Tests

- New: `crates/rtc/tests/rtc_set_direction_tests.rs` (native offer follows `SetDirection`).
- New: `crates/bare/src/browser_webrtc_direction_tests.rs`. It failed before the shim change (`a=inactive|a=inactive`) and passes after.
- `t` and the `bare-rtc` transceiver and loopback tests pass.
- Live on arjun-e16, Teams test call: Bare opened a speaker and a microphone stream while the call was live. The speaker played the echo bot prompt. The microphone was a null sink that played "Purple elephant number forty two". The bot played the phrase back (checked with whisper-cli on the speaker monitor).

## Not tested

- A call with a second person.
- Video: a video transceiver gets a track, but Bare sends no video.

## Cost

Not measured. The change runs only in WebRTC calls.
