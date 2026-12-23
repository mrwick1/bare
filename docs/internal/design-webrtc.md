# Design: WebRTC for Teams calls

Status: draft 2, for the owner's review. Council round 1 reviewed draft 1. No browser code is built yet. Two prototypes are built and measured (`tools/webrtc-proto/`).

Date: 2026-12-23.

## Goal

Teams in Bare must make and receive calls. The first target is a 1:1 audio call with a microphone and a speaker. Video, screen share and group meetings come later, each with its own design note.

The main focus of Bare applies with more force here: a call runs for an hour, so every instruction per packet and every byte per call counts. We do not copy how other browsers build WebRTC when a simpler path costs less. Each choice below that differs from a usual browser says why.

## The problem now

Teams shows the dialog "You can't receive or make calls right now." at start. The gate is in the calling bundle (`calling-pluginless-355423aca28d8867.js`):

```js
static hasMediaApi(){return navigator.getUserMedia&&"u">typeof RTCPeerConnection ...}
... if(!hasMediaApi()) throw ...   // buildAgent: not_supported
```

Teams makes `navigator.getUserMedia` itself from `navigator.mediaDevices.getUserMedia`. So the gate needs only `navigator.mediaDevices.getUserMedia` and `RTCPeerConnection`. `AudioContext` is not in the gate. To verify by a trace: that nothing else in the main bundle shows the same dialog.

The dialog also took the focus from the message box, and the typed letters ran as shell keys. That bug is fixed apart from WebRTC (#1390).

## What Teams uses

Name counts in the calling bundle. Counts are only a guide. The build steps test the real call paths.

| API                                                                                                                                                                                        | Use in Teams        | First target   |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------- | -------------- |
| `RTCPeerConnection`: offer, answer, `rollback` (3), transceivers, `addTrack`, `replaceTrack`, trickle ICE                                                                                  | signaling           | yes            |
| `setCodecPreferences` (9), `RTCRtpReceiver.getCapabilities` (26 for `getCapabilities`)                                                                                                     | codec order         | yes            |
| `createDataChannel` (4): `"probe"` (reconnect probe), `"local-ip-hydra-player-ice-candidates"` (address collector)                                                                         | probes              | yes, minimal   |
| `getStats` (45): `inbound-rtp` with `audioLevel`, `totalAudioEnergy` (9), `jitterBufferDelay` (23), `concealedSamples`; `outbound-rtp`; `candidate-pair` through `selectedCandidatePairId` | quality             | yes            |
| ICE servers: `turn:` UDP and TCP, `turns:` (2), `iceServerTransport:"udp,tcp,tls"`, `iceTransportPolicy` (13)                                                                              | relay               | yes            |
| Opus with `enforceOpusFmtp:{usedtx:1}`                                                                                                                                                     | audio               | yes            |
| `navigator.mediaDevices`: `getUserMedia`, `enumerateDevices` (41), `devicechange`, `setSinkId` (12)                                                                                        | devices             | yes            |
| `AudioContext` (45): `createMediaStreamSource` (6), `createAnalyser` (5), `createMediaStreamDestination` (4), gain, buffer sources                                                         | meters, tones       | yes            |
| `AudioWorkletNode` (4): `decoder-worklet-processor`, `encodedStreamsTimer`, `encodedStreamsRenderer`, a watermark node                                                                     | encoded-stream path | no (see below) |
| `createEncodedStreams` (6), `RTCRtpScriptTransform` (2)                                                                                                                                    | encoded-stream path | no             |
| `H264` (69), `simulcast` (64), `transport-cc` (8), `VideoFrame` (4)                                                                                                                        | video               | no             |

The worklets belong to the encoded-stream path. Hypothesis: when `createEncodedStreams` and `RTCRtpScriptTransform` do not exist, Teams takes the plain path, and no worklet is needed. Step 2 checks it.

## Measured: the two cores

Council round 1 found that the `webrtc` crate is now a thin layer over `rtc` 0.21.5, a sans-IO core with no async runtime. Draft 1 compared an old release. So we built one loopback prototype on each core and measured them.

Prototype: two peers in one process, each on its own thread with a blocking UDP socket and a read timeout, ICE on loopback, DTLS, SRTP. Each peer sends one 120-byte packet every 20 ms (one Opus frame) for 30 s after it connects. `base-loop` is the same traffic with no WebRTC. Machine: archMachine. 3 runs each. Instructions: `perf stat -e instructions:u`. Memory: `VmHWM` of the process at the end. Sizes: stripped release binaries.

| Build                                 | Instructions, 30 s call (3 runs) | Setup, no call (`SECS=0`) | Per second of call, both peers | Peak memory | Binary             | Connect |
| ------------------------------------- | -------------------------------- | ------------------------- | ------------------------------ | ----------- | ------------------ | ------- |
| `base-loop` (no WebRTC)               | 3.25M, 3.46M, 3.45M              | -                         | 0.1M                           | 2.6 MiB     | 0.39 MB            | -       |
| `rtc` + `ring`                        | 91.0M, 91.1M, 90.9M              | 6.8M                      | 2.8M                           | 6.6 MiB     | 5.28 MB            | 3 ms    |
| `rtc` + `aws-lc-rs`                   | 544.8M, 543.5M, 545.4M           | 458M                      | 2.9M                           | 7.6 MiB     | 7.43 MB            | 32 ms   |
| `str0m` + `rust-crypto`               | 615.1M, 614.7M, 612.6M           | 474M                      | 4.7M                           | 8.9 MiB     | 7.22 MB            | 35 ms   |
| `str0m` + `openssl` (system `libssl`) | 187.1M, 187.1M, 189.1M           | 45M                       | 4.7M                           | 14.3 MiB    | 3.54 MB + `libssl` | 7 ms    |

Spread: under 1.1% for instructions in every row. The machine had a load average of about 12 during the 30 s runs. Instruction counts are trusted under load; the connect times are not.

What the numbers say:

- The steady cost of the core is small for both: 1.4M to 2.4M instructions per second per peer. At 3 GHz and about 2 instructions per cycle, that is under 0.05% of one core. The real cost of a call is Opus, the audio path and echo cancellation, not the core.
- The setup cost is the crypto library. `aws-lc-rs` spends about 450M instructions before the first packet. `str0m`'s `rust-crypto` option pulls `aws-lc-rs` through `dimpl` and `rcgen` (`cargo tree`: `aws-lc-sys v0.48.0`), so it has the same cost. `ring` spends 6.8M.
- `rtc` with `ring` is the cheapest in every column except binary size against `str0m` with `openssl`. That row loads `libssl` at run time and uses 2.2 times the memory.
- `rtc` has no `tokio` in its tree (`cargo tree -e normal`).

## Design

### Core: `rtc` 0.21.5 with `ring`

Chosen because it measured cheapest, and because it has the API Teams calls: offer and answer as separate steps, `rollback`, `setCodecPreferences`, capabilities, `replaceTrack`, `getStats`, data channels, ICE restart, mDNS candidates, and a sans-IO TURN client (`rtc-turn`). With `str0m` we would write our own `RTCPeerConnection` signaling state, SDP layer and TURN client. Its README says it is "deliberately not a standard `RTCPeerConnection` API".

Later, to remove `ring` (to verify): `rtc` takes a crypto provider through a trait (`RTCCryptoProvider`: AEAD, CBC, hash, HMAC, key exchange, signing, random). `bare-tls` has AES-GCM with AES-NI and PCLMULQDQ, SHA-2, HMAC and X25519. It has no ECDSA signing, and its ECC runs in variable time (`crates/tls/src/ecc.rs`: "Never use this code to multiply a secret that lives for long"). A provider on `bare-tls` needs a constant-time P-256 signer first. We do this only if a measurement shows `ring` costs too much binary size.

### Threads: one call thread, one audio thread

- The page thread never sees a media packet. JS holds handles: `RTCPeerConnection`, `MediaStreamTrack`, sender, receiver. Commands (`setLocalDescription`, `addTrack`) go to the call thread as messages. Events come back as tasks on the page queue, as `WebSocket` events do.
- One call thread per process owns all `RTCPeerConnection` cores, all UDP and TCP sockets, Opus, SRTP, the jitter buffers and the mixer. It blocks on its sockets with a read timeout set to the next deadline, as in the prototypes. This follows `decisions.md` ("Worker threads, not async I/O and not a poll loop"). A usual browser runs a network thread, a worker thread and an audio thread per call. We run one, because a 1:1 audio call carries 100 packets a second and the prototypes show the core needs under 0.05% of a core.
- One audio thread does the blocking device I/O: it reads 10 ms of microphone audio, and writes 10 ms of playback. It hands frames to the call thread through two fixed rings of 10 ms frames, with no allocation per frame. It wakes the call thread with one write to a socket pair that the call thread already reads, so the call thread needs no second way to wait.
- The code stays cold. No thread starts until a page makes its first `RTCPeerConnection` or calls `getUserMedia`. Both threads end 30 s after the last call ends.

### Work we remove

Each item takes a whole kind of work away. A usual browser does that work.

1. **Silence costs nothing.** Teams sets `usedtx=1`. The audio thread computes the energy of each 10 ms frame (one pass, 480 samples). When the voice activity check says silence, the call thread does not run Opus, SRTP or `sendto` for that frame. Opus DTX sends one frame every 400 ms in silence. In a 1:1 call each side talks less than half the time (hypothesis: about 40%), so most send work goes away.
2. **No audio graph unless JS builds one.** `AudioContext` makes no render thread. An `AnalyserNode` on a microphone stream reads the last 2,048 samples from a ring that the audio thread fills anyway, and runs its FFT only when JS calls `getByteFrequencyData` or `getFloatTimeDomainData`. Teams reads it for the level meter a few times a second, not 100 times. Buffer sources (ring tones) go to the same mixer as remote audio.
3. **One playback stream.** All remote tracks and all tones mix on the call thread into one PulseAudio stream. One device write per 10 ms, not one per source.
4. **Echo cancellation that someone else already pays for.** If the system has an echo-cancel source and sink (arjun-e16 loads `libpipewire-module-echo-cancel` from `~/.config/pipewire/pipewire.conf.d/60-echo-cancel.conf`), Bare records from `echo-cancel-source` and plays to `echo-cancel-sink`. Bare pays nothing for AEC. Bare never loads or unloads a module and never changes the default device.
5. **Stats on demand.** The call thread keeps counters in a fixed struct per stream. `getStats` asks for one snapshot and builds the JS objects then. Nothing is built per second when no page asks.
6. **Relay only when the page asks for it, and few candidates by default.** When the page sets `iceTransportPolicy: "relay"`, Bare gathers only relay candidates: no interface listing, no STUN to other servers. Without that policy Bare gathers one host candidate per default-route interface, plus server-reflexive and relay candidates. It does not list every interface (Docker and VPN bridges add checks that never succeed). Before the user allows the microphone, host addresses are hidden behind mDNS names (`rtc` has `MulticastDnsMode`).
7. **No SCTP until a data channel is made.** `createDataChannel` starts the SCTP association lazily. Teams makes one only for probes.
8. **No video code paths at all** in the first version. `getCapabilities("video")` returns no codecs, so Teams does not offer video (hypothesis: to verify that Teams accepts that and keeps audio).
9. **Opus at the cheapest setting that keeps quality**: complexity 5, 20 ms frames, in-band FEC on (Teams' fmtp asks for `useinbandfec=1`, hypothesis). Measure complexity 5 against 10 for CPU and quality before we fix it.

### Echo cancellation when the system has none

Order of choice, checked when `getUserMedia` starts:

1. An existing echo-cancel source and sink pair (above).
2. In-process AEC through `libspa-aec-webrtc.so`. Both machines have it (`/usr/lib/spa-0.2/aec/` on Arch, `/usr/lib64/spa-0.2/aec/` on openSUSE). It exports `spa_handle_factory_enum`. The interface `spa_audio_aec` (`spa/interfaces/audio/aec.h`) is plain C: `init`, then `run(rec[], play[], out[], n_samples)`. No exec, no change to the audio graph, no C++ shim. The call thread already has both signals: the playback mix it writes and the microphone frames it reads. The Arch plugin links `libwebrtc-audio-processing-1`, the openSUSE one links version 2. Bare only sees the SPA interface, so the version does not matter.
3. None. The call page shows a note: "Use headphones: no echo cancellation."

The sandbox stays as it is: `execve` stays denied. Option 1 and 2 need no exec. A `dlopen` of the SPA plugin needs read access to `/usr/lib*/spa-0.2`, which the sandbox already gives (`/usr`).

### Devices and permission

- Devices come from PulseAudio through `libpulse.so` (`pa_context` list calls), on the audio thread. Ids are an HMAC of the device name with a key per profile and origin, as browsers do, so a site cannot track the user across sites with them.
- Before permission: `enumerateDevices` gives one default input and one default output, with empty labels.
- Permission: a prompt in the shell, per origin, only in a secure context, only from a top-level page or a frame that the top-level page allows (`allow="microphone"`). The answer is stored in the profile. `permissions.bin` already keeps permission decisions per origin, and `microphone` is a known permission name (`browser_notification.rs`). The tab shows a microphone mark while a track is live. A navigation, a closed tab or a revoke stops every track of that page at once.
- `bare-drive` has a policy flag to allow or deny without a prompt, for tests.

### Network

- UDP and TCP sockets on the call thread. Seccomp denies no socket call that we need, and Landlock limits only files (checked in `crates/os/src/sandbox.rs`).
- TURN over UDP and TCP: `rtc-turn` client, sans-IO, driven by the call thread.
- TURN over TLS (`turns:`): `rtc-turn` has a `rustls` option. We do not take it. The TCP stream goes through `bare-tls`, which already does TLS 1.2 and 1.3 for HTTPS with the system trust store. The TURN client only sees the clear stream.
- DTLS: a new ECDSA P-256 certificate per `RTCPeerConnection` (made by `ring` through `rcgen`). The remote fingerprint in the SDP is always checked.

### JS objects

- `RTCPeerConnection`, `RTCRtpTransceiver`, `RTCRtpSender`, `RTCRtpReceiver`, `RTCDataChannel`, `RTCIceCandidate`, `RTCSessionDescription`, `MediaStream`, `MediaStreamTrack`, `navigator.mediaDevices`, `AudioContext` and its nodes. Each is a host object with a handle. Its state lives on the call thread. The JS side keeps only what the spec says JS can read at once (`signalingState`, `localDescription`), updated by the event tasks.
- `HTMLMediaElement.srcObject` takes a `MediaStream`. Today `browser_media.rs` throws a `TypeError` for any value that is not `null`. A remote audio track then plays through the call thread mixer, not through the media player.
- Not exposed in the first version: `createEncodedStreams`, `RTCRtpScriptTransform`, `AudioWorklet`. A page that checks for them sees that they are missing.
- A flag keeps all of this off until step 9 passes: `BARE_WEBRTC=1`. Without the flag, Teams keeps its current behavior (the dialog), and no half-working call can start.

## Build steps

Each step has its own tests and progress file. Most steps are about 300 lines. Steps 6 and 7 are split because they are larger.

1. Crate `bare-rtc`: the call thread with `rtc` and `ring`, the command and event messages, and a Rust test of two peers on loopback (the prototype as a test). No JS.
2. JS signaling behind the flag: `RTCPeerConnection` offer, answer, `rollback`, transceivers, `addTrack`, `replaceTrack`, `setCodecPreferences`, `getCapabilities`, ICE events, minimal `createDataChannel`. Test: a local page that connects two `RTCPeerConnection` objects in one Bare page and sends a data channel message. Also trace which APIs Teams reads at start with the flag on.
3. ICE policy and TURN: default-route host candidates, mDNS names before permission, `relay` policy, TURN over UDP, TCP and TLS (`bare-tls`). Test: an in-process TURN server (`rtc-turn` has a server module) with the direct path blocked by the test. No daemon.
4. Devices and permission: `enumerateDevices`, `devicechange`, ids per origin, the shell prompt, the profile entry, revoke and teardown on navigation, the `bare-drive` policy flag.
5. The audio thread and `getUserMedia({audio})`: capture and playback in 10 ms frames, the rings, the energy and voice activity check, the echo device choice (existing pair, else SPA AEC, else none).
6. Opus and media:
   - 6a. `libopus` through `dlopen`: encode with DTX and FEC, decode, RTP send and receive.
   - 6b. Jitter buffer and loss cover: a target delay that follows measured jitter, Opus FEC and PLC (decode with no packet) for lost frames, the mixer, `srcObject`.
7. `AudioContext` and stats:
   - 7a. `AudioContext` minimum: `createMediaStreamSource`, lazy `AnalyserNode`, `GainNode`, `createMediaStreamDestination`, buffer sources, `destination`, `resume`, `suspend`, `close`.
   - 7b. `getStats` with the fields Teams reads: `audioLevel`, `totalAudioEnergy`, `totalSamplesDuration`, `jitterBufferDelay`, `jitterBufferEmittedCount`, `concealedSamples`, `silentConcealedSamples`, packet and byte counts, `candidate-pair` with `currentRoundTripTime` and the `selectedCandidatePairId` link.
8. Offline call test: a local page that runs the same call order as Teams (offer from the remote, `setRemoteDescription`, codec preferences, answer, trickle ICE through TURN). Bare to Bare, with 5% packet loss and 40 ms jitter added by the test relay. It checks that audio arrives, that DTX stops packets in silence, and that `getStats` fields move.
9. Live: a 1:1 Teams audio call between Bare on arjun-e16 and Teams on a phone, with the flag on. Then the flag goes away.
10. Measure (below), then decide on the `bare-tls` crypto provider.

## How we measure

- A 5 minute 1:1 audio call, 3 runs, Bare against Chrome on the same call: CPU instructions of the process (`perf stat`), CPU time, peak PSS, binary size.
- Mouth-to-ear delay: a tone into the far side, the time until it comes out (loopback cable or a virtual device pair).
- Idle cost: Bare with no call, before and after the change, on the cost rows. The new code must not raise idle memory or start-up instructions. Hypothesis: code that never runs adds no resident memory, because its pages are never read. To verify with the cost rows.
- Silence: the share of frames that DTX skips in a real call.

## Risks

- Teams may change the bundle. The gate and the API list come from one build of 2026-12-23.
- Teams may need video capabilities to place an audio call (item 8 above). Step 2 checks it.
- The Chrome user agent of Bare (`Chrome/155.0.0.0`, `browser_web.rs`) may send Teams down Chromium-only paths. Step 2 traces the paths that Teams takes.
- The SPA AEC interface is not a stable public API. If its version changes, Bare falls back to "no echo cancellation" and says so.
- Windows: the core and the call thread are OS-independent. The audio thread and device list need WASAPI, and Opus loading needs a Windows library path (`bare_os` `dlopen` returns `None` off Linux today). Out of scope for the first target.

## Questions for the owner

1. Core `rtc` with `ring`, and a `bare-tls` crypto provider only if `ring` proves too large?
2. One call thread for all calls, plus one audio thread?
3. Echo order: existing echo-cancel devices, then the SPA plugin, then none with a note?
4. The flag `BARE_WEBRTC=1` until the live call passes?

## Change log

- Draft 1 (#1389): recommended `str0m`, echo cancellation through `pactl load-module`.
- Draft 2: council round 1 (Opus 6/10, GPT 5/10, Gemini 6/10). Changed: `rtc` measured and chosen; `pactl` removed (the sandbox denies `execve`); TURN over TLS, `rollback`, data channel probes, capabilities and stats fields added; IP privacy rule; one call thread; the flag; an offline test step; the "work we remove" list.
