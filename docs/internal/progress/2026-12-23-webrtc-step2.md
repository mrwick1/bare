# WebRTC step 2: page API and audio in the call thread (2026-12-23)

Design: `docs/internal/design-webrtc.md` (draft 6). The API exists only with `BARE_WEBRTC=1`.

## What changed

- `bare-rtc` (`crates/rtc/src/lib.rs`): the call thread takes requests with a number and answers each with one reply. It handles offers, answers, local and remote descriptions, candidates, transceivers, data channels and close.
- `setLocalDescription` checks the page's SDP against the last SDP that `rtc` made. A change to ICE credentials, the DTLS fingerprint, the setup role or the media sections is `InvalidModificationError`. Other edits pass, and `rtc` gets its own SDP.
- Gathering: with microphone permission, one host candidate on the default-route address. Gathering then ends. STUN and TURN are not done.
- Audio: while a connection with an audio sender is connected and the microphone is granted, the call thread opens PulseAudio. It encodes each captured 20 ms frame with Opus and sends it on every connected call. It decodes received Opus into the speaker ring. A full ring drops the frame.
- `crates/bare/src/shims/webrtc.js`: `RTCPeerConnection`, `RTCSessionDescription`, `RTCIceCandidate`, `RTCRtpSender`, `RTCRtpReceiver`, `RTCRtpTransceiver`, `RTCDataChannel`, `MediaStream`, `MediaStreamTrack`, `MediaDevices` and `RTCStatsReport`.
- `crates/bare/src/browser_webrtc.rs`: the native `rtc(op, ...)`, and the event drain that `Browser::run_streams` calls.
- `navigator.mediaDevices`: `getUserMedia({audio})`, `enumerateDevices`. Video gives `NotFoundError`.

## Tests

- `cargo test -p bare-rtc`: 15 passed. New: data channel both ways, a refused SDP edit, an allowed codec edit.
- `t crates/bare/src/browser_webrtc_tests.rs`: 2 passed. Two connections in one page connect over loopback, open a data channel, send messages both ways and fire `track`.

## Cost

- Release binary: 24,014,296 bytes before, 29,103,560 bytes after (+5,089,264, 4.85 MiB). The design budget is +5.0 MB. Hypothesis: part of the growth comes from other merges, because the base binary was built from an earlier main.
- No cost rows: the new code runs only on pages that read the WebRTC names with `BARE_WEBRTC=1`.

## Not done or not tested

- Audio capture and playback are not tested in an automated test. A live call test follows.
- With no decision for the origin, `BARE_WEBRTC=1` grants the microphone. There is no prompt.
- `getStats` gives an empty report. `bufferedAmount` is 0.
- Opening PulseAudio has no time limit, and it runs on the call thread.
- Windows: not built or tested.
