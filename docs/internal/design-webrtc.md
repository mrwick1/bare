# Design: WebRTC for Teams calls

Status: draft for the owner's review. No code is built yet.

Date: 2026-12-23.

## Goal

Teams in Bare must make and receive calls. The first target is a 1:1 audio call with a microphone and a speaker. Video, screen share and group meetings come after it.

## The problem now

Teams shows the dialog "Something went wrong. You can't receive or make calls right now." at start. The dialog takes the focus. When the focus leaves the message box, Bare leaves insert mode, so the next letters run as Bare shortcut keys. In the 2026-12-23 run on arjun-e16, the letters followed a hint link and left Teams.

Bare has none of these APIs: `RTCPeerConnection`, `MediaStream`, `MediaStreamTrack`, `navigator.mediaDevices` (`getUserMedia`, `enumerateDevices`), `AudioContext`. It has `WebSocket`, `ServiceWorker` and `Notification`.

## What Teams uses

Counts of names in `calling-pluginless-355423aca28d8867.js` (3.5 MB), the Teams calling bundle of 2026-12-23:

| Name                                            | Count | What it means for us                                      |
| ----------------------------------------------- | ----- | --------------------------------------------------------- |
| `RTCPeerConnection`                             | 19    | Required.                                                 |
| `enumerateDevices`                              | 41    | Required. The device menu and the start check use it.     |
| `mediaDevices`                                  | 16    | Required.                                                 |
| `AudioContext`                                  | 45    | Required. Level meters, mixing, ring tones.               |
| `AudioWorkletNode`                              | 4     | Hypothesis: needed for noise suppression only.            |
| `createMediaStreamSource`, `createAnalyser`     | 6, 5  | Required for the level meter.                             |
| `setSinkId`                                     | 12    | Speaker choice. A stub that accepts `""` is enough first. |
| `getStats`                                      | 45    | Required. Teams reads it all through a call.              |
| `setCodecPreferences`                           | 9     | Required.                                                 |
| `transport-cc`                                  | 8     | Bandwidth estimate. Needed for video, not for audio.      |
| `simulcast`                                     | 64    | Video only.                                               |
| `H264`                                          | 69    | Video codec. `VP8` and `VP9` appear once each.            |
| `opus`                                          | 8     | Audio codec.                                              |
| `createEncodedStreams`, `RTCRtpScriptTransform` | 6, 2  | Hypothesis: end-to-end encryption only.                   |
| `createDataChannel`                             | 4     | Hypothesis: not on the audio path.                        |

To verify before step 1: which of these the start check reads. The check fails at once, so it reads only some of them. A trace of property reads on `window` and `navigator` gives the list.

## What a call needs

1. JS API: `RTCPeerConnection` with unified plan SDP, transceivers, `addTrack`, `ontrack`, trickle ICE, `getStats`. `MediaStream`, `MediaStreamTrack`, `getUserMedia`, `enumerateDevices`, `devicechange`. `AudioContext` with a source node, an analyser, a gain node and the destination. A media element plays a remote stream through `srcObject`.
2. Network: ICE with host, server-reflexive (STUN) and relay (TURN over UDP and TCP) candidates. Teams relays most media through its own TURN servers.
3. Security: DTLS 1.2 with a self-signed ECDSA P-256 certificate, the `use_srtp` extension, then SRTP with `AES_CM_128_HMAC_SHA1_80` or AEAD-AES-GCM.
4. Media transport: RTP and RTCP (sender and receiver reports, NACK, PLI), a jitter buffer, packet loss cover.
5. Audio: capture and playback through PulseAudio or PipeWire, Opus encode and decode, echo cancellation, noise suppression and gain control.
6. Video (later): camera capture through PipeWire, H.264 encode and decode, bandwidth estimate (transport-cc, GCC).

## What the machines already have

Both arjun-e16 (openSUSE) and archMachine (Arch) have these system libraries:

- `libopus.so.0`: Opus encode and decode.
- `libsrtp2.so.1`: SRTP.
- `libwebrtc-audio-processing-2.so.1`: the echo canceller (AEC3), noise suppression and gain control of libwebrtc. PipeWire depends on it. Its API is C++ only.
- `libnice.so.10`: ICE (GLib based).
- `libvpx.so.12`, `libopenh264.so` (H.264 encode on openSUSE, where `libx264` is missing).
- FFmpeg 9 with `libopus`, `libvpx` and an H.264 encoder (`libx264` on Arch, `libopenh264` on openSUSE).

Bare already has:

- `bare-media`: FFmpeg through `dlopen`, and audio output through `libpulse-simple`.
- `bare-tls`: AES, AES-GCM, SHA-1, SHA-256, HMAC, HKDF, the TLS 1.2 PRF, X25519, ECDSA and RSA verification, X.509 parsing. It has no ECDSA signing and no DTLS record layer.
- A JS host with promises, events, workers and the media element.

## Designs

### A. A sans-IO Rust stack (`str0m`) on Bare's event loop

`str0m` (MIT or Apache-2.0) is a WebRTC library with no IO and no async runtime. The caller gives it UDP packets and the time, and takes out packets to send and events. It has ICE (lite and full), DTLS, SRTP, SDP, RTP, RTCP, NACK, and a GCC bandwidth estimate.

- Data structures: one `Rtc` object per peer connection, owned by the network thread. The JS `RTCPeerConnection` holds an index into a table of them. Media frames cross between threads in bounded ring buffers.
- Algorithm: one poll loop per network thread, driven by socket readiness and the next timeout that `Rtc` gives. No task per packet.
- Audio: Opus through `libopus` (`dlopen`), capture and playback through `libpulse-simple` (record and playback streams), echo cancellation through the PipeWire echo-cancel source when it exists. See "Echo cancellation".
- Memory: hypothesis, about 2 to 4 MiB per connection with an audio track (jitter buffer, Opus state, DTLS state). To verify with a build.
- Code size: hypothesis, about 1.5 to 2.5 MiB more in the binary. To verify.
- The crypto backend is a feature of `str0m` 0.26.0: `aws-lc-rs` (the default), `openssl`, `rust-crypto`, `wincrypto` and `apple-crypto`. Hypothesis: `rust-crypto` adds no C code. To verify: its binary size and speed, and whether a backend on the `bare-tls` primitives (plus a new ECDSA P-256 signer) is possible through the same crate interface.
- Gain: the shortest path to a working call. Most work is the JS API and the audio path, which every design needs.
- Cost: a new dependency tree. TURN over TCP and TLS is outside `str0m`, so we write it (it is small: STUN framing over a TCP stream).

### B. `webrtc-rs` (a Rust port of Pion)

- It has the full stack, data channels included.
- It needs `tokio` and spawns tasks per component. Bare has no `tokio`. That adds a runtime, threads, and memory for each connection.
- Hypothesis: 3 to 5 times the memory of A per connection, and more binary size. To verify.
- Rejected because of the main focus (CPU, memory and time to ready), unless A fails a check.

### C. Our own stack on `bare-tls`

- We write STUN, ICE, the DTLS 1.2 record layer and handshake, SRTP, SDP, RTP and RTCP.
- Best fit for memory and binary size, and no new dependency.
- Hypothesis: 6,000 to 9,000 lines before the first audio call, against 2,000 to 3,000 for A. The DTLS handshake (retransmit, epochs, cookies), ICE (pair checks, nomination, consent) and the RTCP rules are each a large topic with many edge cases that Teams will hit.
- It can replace A later, one layer at a time, if A costs too much.

### D. libwebrtc (Google, C++)

- Everything is there and tested at scale, Chrome included.
- No Linux distribution packages it as a library. A build is about 20 MiB, uses its own toolchain (`gn`, `ninja`, its own clang and libc++), and has a C++ API that needs a C shim.
- Rejected: the build and the size go against the main focus and the plain `cargo` build.

### Comparison

|                                          | A: `str0m`     | B: `webrtc-rs` | C: own stack   | D: libwebrtc     |
| ---------------------------------------- | -------------- | -------------- | -------------- | ---------------- |
| Lines before the first call (hypothesis) | 2,000 to 3,000 | 2,000 to 3,000 | 6,000 to 9,000 | 3,000 (shim)     |
| New runtime                              | no             | `tokio`        | no             | its own threads  |
| Memory per call (hypothesis)             | low            | high           | lowest         | high             |
| Binary growth (hypothesis)               | 1.5 to 2.5 MiB | 4 MiB or more  | under 1 MiB    | about 20 MiB     |
| Build                                    | `cargo`        | `cargo`        | `cargo`        | `gn` and `ninja` |
| Risk with Teams                          | medium         | medium         | high           | low              |

Recommendation: A. It removes the most work, it fits the one-thread event loop of Bare, and it does not add a runtime. The JS API, the audio path and the device layer that we build for A stay the same if we change the core to C later.

## Echo cancellation

A call without echo cancellation is not usable on a laptop speaker. Three options:

1. The PipeWire echo-cancel module (`libpipewire-module-echo-cancel`). It gives a virtual source with the echo removed. Bare records from it. No code in Bare. It needs the module loaded, which is a user setting today. Bare can load it for the call through `pactl load-module module-echo-cancel` and unload it after the call. To verify: that this works without root on both machines.
2. `libwebrtc-audio-processing-2` through a small C++ shim. The same code as option 1, inside Bare. A C++ shim adds a C++ build step.
3. Speex echo cancellation (`libspeexdsp`). Simpler, but worse than AEC3.

Recommendation: option 1 first, with a fallback to no echo cancellation and a note in the call page. Option 2 later if option 1 fails on a machine.

## Platform layer

- Linux: devices from PulseAudio (`pa_context` list calls through `libpulse.so`) or PipeWire. Camera later through PipeWire and the camera portal.
- Windows: WASAPI for audio. The core stays OS-independent: device access goes through `bare-os`, as audio output does now.
- The sandbox: the window sandbox must allow UDP sockets, the PulseAudio socket (already allowed for playback), and the PipeWire socket. To verify: the seccomp list for `sendmmsg`, `recvmmsg` and UDP `connect`.

## Permissions

A page gets the microphone only after the user allows it. First version: a prompt in the shell, per site, kept in the profile. The tab shows a microphone mark while a track is live.

## Build steps

Each step is one PR of about 300 lines or fewer, with its own tests and progress file.

1. Trace the Teams start check. List the APIs it reads. No code change to Bare, only a progress file.
2. `navigator.mediaDevices.enumerateDevices` and `devicechange` from PulseAudio. Device ids are hashed per profile and origin.
3. `getUserMedia({audio})`: a `MediaStream` with one `MediaStreamTrack` that captures from the default source. The permission prompt.
4. `AudioContext` minimum: `createMediaStreamSource`, `AnalyserNode`, `GainNode`, `destination`, `resume`, `suspend`, `close`. Enough for the Teams level meter and the ring tone.
5. `RTCPeerConnection` signaling with no media: SDP offer and answer, transceivers, `addTrack`, `setCodecPreferences`, trickle ICE events, `getStats` with the stats objects that Teams reads.
6. The network thread with `str0m`: UDP sockets, ICE with STUN, connection state events. Test against a local peer and against a public STUN server.
7. TURN over UDP and TCP.
8. Audio send and receive: Opus through `libopus`, RTP, the jitter buffer, playback of a remote track through a media element.
9. Echo cancellation through the PipeWire module.
10. The live check: a 1:1 Teams audio call between Bare on arjun-e16 and Teams on a phone. Record CPU and memory against Chrome.

After step 10: camera, H.264, transport-cc, simulcast, screen share, and group meetings, each with its own design note.

## How we measure

- CPU and PSS of Bare through a 5 minute 1:1 audio call, 3 runs, against Chrome on the same call.
- Mouth-to-ear delay with a loopback test (a tone in, the time until it comes out).
- Binary size and memory at idle with no call: they must not grow by more than the cost rule allows. All WebRTC code stays cold until a page makes an `RTCPeerConnection`.

## Questions for the owner

1. Design A (`str0m`) as the core, with the right to move to C later?
2. The crypto backend of `str0m`: `rust-crypto` (hypothesis: no C code), `openssl` (`libssl` is on both machines), or later a backend on the `bare-tls` primitives?
3. Echo cancellation through the PipeWire module first?
4. The permission prompt: per site and kept in the profile, as in Chrome?
