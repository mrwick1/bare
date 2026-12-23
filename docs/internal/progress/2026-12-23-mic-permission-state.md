# 2026-12-23: `permissions.query` gives the microphone decision

## Problem

The Teams test call ended with "Microphone: Muted". Teams called `setMuted(true)` on the audio sender before the offer.

## Cause

`permissions.query({name: "microphone"})` always gave "prompt". `getUserMedia` grants the microphone when the origin has no decision. Teams reads the state before a call and starts the call muted when it is not "granted".

## Fix

With `BARE_WEBRTC=1`, the microphone state uses the rule of `getUserMedia`. No decision or a grant gives "granted". A refusal or an insecure context gives "denied".

## Tests

- New: `crates/bare/src/browser_permissions_mic_tests.rs`. It failed before the fix (`prompt|got`) and passes after.
- Live: the Teams test call on arjun-e16 ends with "Microphone: Connected". Before, it gave "Muted".

## Cost

Not measured. The change runs only in `permissions.query`.
