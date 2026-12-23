# Design: WebRTC for Teams calls

Status: draft 3, for the owner's review. Council rounds 1 and 2 reviewed drafts 1 and 2. No browser code is built yet. Two prototypes are built and measured (`tools/webrtc-proto/`).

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
| `RTCPeerConnection`: offer, answer, `rollback` (3), transceivers, `addTrack`, `replaceTrack`, trickle ICE. Teams edits its own offer before `setLocalDescription` (`sdpTransform.toLocal`) | signaling           | yes            |
| `setCodecPreferences` (9), `RTCRtpReceiver.getCapabilities` (26 for `getCapabilities`)                                                                                                     | codec order         | yes            |
| `createDataChannel` (4): `"main-channel"` on the call connection, `"probe"` (reconnect probe), `"local-ip-hydra-player-ice-candidates"` (address collector)                              | call and probes     | yes            |
| `getStats` (45): `inbound-rtp` with `audioLevel`, `totalAudioEnergy` (9), `jitterBufferDelay` (23), `concealedSamples`; `outbound-rtp`; `candidate-pair` through `selectedCandidatePairId` | quality             | yes            |
| ICE servers: `turn:` UDP and TCP, `turns:` (2), `iceServerTransport:"udp,tcp,tls"`, `iceTransportPolicy` (13)                                                                              | relay               | yes            |
| Opus with `enforceOpusFmtp:{usedtx:1}` (no `useinbandfec` in the bundle)                                                                                                                  | audio               | yes            |
| `navigator.mediaDevices`: `getUserMedia`, `enumerateDevices` (41), `devicechange`; `HTMLAudioElement.prototype.setSinkId` (12); `navigator.permissions.query`                             | devices             | yes            |
| `AudioContext` (45): `createMediaStreamSource` (6), `createAnalyser` (5, `fftSize=32768`), `createMediaStreamDestination` (4), gain, buffer sources                                         | remote audio, meters, tones | yes    |
| `AudioWorkletNode` (4): `decoder-worklet-processor`, `encodedStreamsTimer`, `encodedStreamsRenderer`, a watermark node; `wasmvqe` when the server config turns it on                         | encoded-stream path | no (see below) |
| `createEncodedStreams` (6), `RTCRtpScriptTransform` (2)                                                                                                                                    | encoded-stream path | no             |
| `H264` (69), `simulcast` (64), `transport-cc` (8), `VideoFrame` (4)                                                                                                                        | video               | no             |

The worklets belong to the encoded-stream path. The bundle sets `useInsertableStreams:!1` by default. Hypothesis: when `createEncodedStreams` and `RTCRtpScriptTransform` do not exist, Teams takes the plain path, and no worklet is needed. Step 2 checks it.

How Teams plays remote audio (`connectStream`): it makes `new Audio()`, sets `srcObject` to the remote stream, sets `muted = true`, and calls `play()`. Then it routes the stream through `AudioContext`: `createMediaStreamSource` → `GainNode` → `createMediaStreamDestination`, and sets that destination stream as the `srcObject` of a second audio element. So `srcObject` alone gives a silent call. The first audible step must carry this whole chain.

Other gates seen in the bundle:

- `buildAgent` rejects the call when `detectH264Support` is on and an offer with H.264 fails. The production config that we downloaded has `callingEnableH264SupportDetection` false. Step 2 checks it with the flag on.
- `hasHeaderExtensionsApi` reads `RTCRtpTransceiver.prototype.setHeaderExtensionsToNegotiate`. We do not expose it. Step 2 checks that Teams then skips that path.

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
| `rtc` + `ring`, rerun (draft 3)       | 95.4M, 95.5M, 96.0M              | 6.8M                      | 3.0M                           | 6.6 MiB     | 5.40 MB            | 3 ms    |
| `rtc` + `ring`, `RTCP=1` (draft 3)    | 115.3M, 115.4M, 115.8M           | 7.2M                      | 3.6M                           | 6.6 MiB     | 5.40 MB            | 3 ms    |

Spread: under 1.1% for instructions in every row. The machine had a load average of about 12 during the 30 s runs. Instruction counts are trusted under load; the connect times are not.

What the numbers say:

- The steady cost of the core is small for both: 1.4M to 2.4M instructions per second per peer. At 3 GHz and about 2 instructions per cycle, that is under 0.05% of one core in user space. `instructions:u` leaves out the kernel work of `sendto` and `recvfrom`. The real cost of a call is Opus, the audio path and echo cancellation, not the core.
- The setup cost is the crypto library. `aws-lc-rs` spends about 450M instructions before the first packet. `str0m`'s `rust-crypto` option pulls `aws-lc-rs` through `dimpl` and `rcgen` (`cargo tree`: `aws-lc-sys v0.48.0`), so it has the same cost. `ring` spends 6.8M.
- `rtc` with `ring` is the cheapest in every column except binary size against `str0m` with `openssl`. That row loads `libssl` at run time and uses 2.2 times the memory.
- `rtc` has no `tokio` in its tree (`cargo tree -e normal`).
- The rows are not quite like for like: the `rtc` rows ran with no interceptors (no RTCP), and `str0m` sends RTCP reports by default. The draft 3 rows close that gap. `RTCP=1` adds the default `rtc` interceptors (NACK, TWCC, RTCP reports). Run on archMachine at a load average under 1.7, 3 runs. The rerun without RTCP is 5% above the first row, with the same code path and a binary that now also links the interceptors (hypothesis: code layout). With RTCP, `rtc` costs 3.6M per second against 4.7M for `str0m`, so `rtc` stays the cheaper core.

## Design

### Core: `rtc` 0.21.5 with `ring`, with a small patch set

Chosen because it measured cheapest, and because it has the API Teams calls: offer and answer as separate steps, `rollback`, `setCodecPreferences`, capabilities, `replaceTrack`, `getStats`, data channels, ICE restart, mDNS candidates, and a sans-IO TURN client (`rtc-turn`). With `str0m` we would write our own `RTCPeerConnection` signaling state, SDP layer and TURN client. Its README says it is "deliberately not a standard `RTCPeerConnection` API".

What `rtc` does not do, so Bare writes it: candidate gathering (the README: it "does no candidate gathering"), the sockets, the TURN allocation loop around `rtc-turn`, and the stream framing for TURN over TCP and TLS.

Bare keeps the `rtc` crates in `vendor/rtc` through `[patch.crates-io]`, with one file that lists each patch and why. Each patch is small and has a test. The patches we know of now:

1. **Edited local descriptions.** `setLocalDescription` rejects any SDP that is not the exact string from `createOffer` or `createAnswer` (`peer_connection/internal.rs:595, 613, 651`). Teams edits the offer first. The patch parses the page's SDP and compares it with the last offer field by field. It applies the changes that we support: codec removal and order, `a=fmtp` parameters (`usedtx`, bit rate), `b=` lines, `rtcp-fb` removal, header extension removal. Any other change gives `InvalidModificationError`. Step 2 logs every change that Teams makes on a real start before we fix the list. Chrome accepts most edits without a check. We accept only what we can apply, so the SDP and the state of the core never differ.
2. **Video with no codecs.** An offer with a video sender and no video codec fails with `ErrSenderWithNoCodecs` (`sdp/mod.rs:700`). The patch writes such a section as rejected (`m=video 0`), as the spec says for a kind that the browser cannot send.

Later, to remove `ring` (to verify): `rtc` takes a crypto provider through a trait (`RTCCryptoProvider`). `bare-tls` has AES-GCM with AES-NI and PCLMULQDQ, SHA-2, HMAC and X25519. It has no ECDSA signing, and its ECC runs in variable time (`crates/tls/src/ecc.rs`). A provider on `bare-tls` needs a constant-time P-256 signer first. We do this only if step 1 shows that `ring` costs too much binary size.

Binary size: `rtc-loop` is 4.9 MB larger than `base-loop`. The Bare binary is 24.0 MB, so the upper limit is about +20%. `rtc` depends on `rustls` and `rcgen` in every build (`Cargo.toml`). Step 1 measures the real growth of the Bare binary with `cargo bloat`. The limit for step 1 is +4 MB. Above the limit, step 1 removes `rustls` from the vendored tree first.

### Threads: one call thread, and PulseAudio's own thread for audio

- The page thread never sees a media packet. JS holds handles: `RTCPeerConnection`, `MediaStreamTrack`, sender, receiver. Commands go to the call thread as messages. Events come back as tasks on the page queue, as `WebSocket` events do.
- One call thread per process owns all `RTCPeerConnection` cores, all UDP and TCP sockets, Opus, SRTP, the jitter buffers and the mixer. It blocks in one `poll()` call on all its sockets and one wake socket, with the timeout set to the next timer of any core. It does not spin. `rustix::event::poll` is already in the tree (`crates/window/src/wayland.rs`). `decisions.md` says "not a poll loop": that rule is about an async runtime and busy waiting. One blocking `poll()` on a few sockets is the smallest way to wait on more than one socket, and it adds no dependency.
- No blocking call runs on the call thread. DNS for ICE server names, TCP connect and the TLS handshake for `turns:` run as one job on the existing network workers (`Client::spawn`). The job gives back a connected socket, or for `turns:` a TLS stream. A TLS stream after the handshake needs non-blocking record reads in `bare-tls` (to verify). If it cannot, a `turns:` connection gets its own thread that does blocking reads and feeds the call thread through a ring and the wake socket. That thread exists only while a `turns:` relay is in use.
- Audio uses the `pa_threaded_mainloop` of `libpulse.so`, not a thread of our own and not `pa_simple`. PulseAudio calls our read and write callbacks on its thread. The callbacks only copy 10 ms frames into or out of two fixed rings, and write one byte to the wake socket. No allocation per frame. The device list uses the same `pa_context`.
- Buffer sizes are set on each stream (`pa_buffer_attr`: `fragsize` and `tlength` of 20 ms, with `PA_STREAM_ADJUST_LATENCY`). Both machines set the PipeWire default to 2 s (`pulse.default.tlength = 96000/48000` in `pipewire-pulse.conf`), and `audio_out.rs` passes no attributes today. Without our own sizes a call could have up to 2 s of delay in each direction (hypothesis). Step 5 measures the delay.
- The code stays cold. Nothing starts until a page makes its first `RTCPeerConnection` or calls `getUserMedia`. The call thread and the PulseAudio context end 30 s after the last call ends. The DTLS certificate is made on the first `createOffer` or `createAnswer`, not in the constructor: Teams makes probe connections that close before they need one.

### Work we remove

Each item takes a whole kind of work away. A usual browser does that work.

1. **Silence costs no send work.** Teams sets `usedtx=1`. The encoder always runs, with `OPUS_SET_DTX(1)`, so Opus keeps its own voice detection and comfort noise state. When Opus gives a DTX frame (2 bytes or less), the call thread sends no RTP packet for it, and the RTP timestamp still moves on. A muted or disabled track skips the encoder too. A local `libopus` probe with 100 silent frames gave a real packet on frames 1–10, then one every 21 frames. We do not add our own energy gate: it would cut the start of words, and Opus decides better.
2. **The audio graph folds into gains.** A usual browser runs a render thread that pulls 128-frame blocks through every node. Bare runs no render thread. When JS connects nodes, Bare walks the graph once and reduces it to one gain per source and output. Example: the Teams chain `MediaStreamSource(remote)` → `GainNode` → `MediaStreamDestination` → `<audio>` becomes "mix the remote track at gain g". A muted `<audio>` element gives gain 0, so the first element in `connectStream` costs nothing. The mixer on the call thread applies the gains. A graph that does not fold (a node type we do not have) gives a `NotSupportedError` when it is connected. Step 7a checks every graph that Teams builds.
3. **Analysers cost nothing until read.** An `AnalyserNode` gets a history ring of its own `fftSize` (Teams asks for 32,768 samples) when it is made, not before. The ring is filled from frames that already exist. The FFT runs only when JS calls `getByteFrequencyData` or `getFloatTimeDomainData`.
4. **One playback stream.** All remote tracks and all tones mix on the call thread into one PulseAudio stream. One device write per 10 ms, not one per source.
5. **Echo cancellation that the system already does.** Bare opens the default source and sink, or the device that the page picks. On arjun-e16 the defaults are `echo-cancel-source` and `echo-cancel-sink` (`libpipewire-module-echo-cancel`), so Bare pays nothing for AEC. Bare never matches device names, never loads a module and never changes the default device.
6. **Stats on demand.** The call thread keeps counters in a fixed struct per stream. `getStats` asks for one snapshot, and the JS objects are built then. The fields that `rtc` leaves to the app (`audioLevel`, `totalAudioEnergy`, `concealedSamples`, `silentConcealedSamples`, jitter buffer delay; `statistics/accumulator/media/app_provided.rs`) come from sums that the decoder and mixer keep per frame: one pass over 480 samples that the mixer reads anyway.
7. **Few candidates, and none that tell more than needed.** With `iceTransportPolicy: "relay"`, Bare gathers only relay candidates: no interface list, no STUN. Otherwise Bare gathers one IPv4 host candidate on the default-route interface, plus server-reflexive and relay candidates. No Docker or VPN bridges. See "IP privacy" for what JS sees.
8. **No SCTP until a data channel is made.** `createDataChannel` starts the SCTP association. Teams makes `"main-channel"` on the call connection, so a call pays for it. A probe connection that makes no channel does not.
9. **No video code paths** in the first version. `getCapabilities("video")` returns no codecs, and a video section is rejected (patch 2). Hypothesis: Teams accepts that and keeps audio. Step 2 checks it.
10. **RTCP as needed, no more.** We take the default `rtc` interceptors only for audio: RTCP sender and receiver reports and NACK. No TWCC and no simulcast header extensions without video. The cost is in "Measured".
11. **Opus at the cheapest setting that keeps quality**: complexity 5, 20 ms frames. Measure complexity 5 against 10 for CPU and quality before we fix it.

### IP privacy

- Before the user allows the microphone, the one host candidate uses an mDNS name. `rtc-ice` hides the base only for `Udp4` and only for the address set as `mdns_local_ip` (`agent/mod.rs:566`). Bare sets that address to the default-route IPv4 address, and gathers no other host candidate. So every host candidate that `rtc-ice` makes is hidden. No IPv6 host candidates before permission.
- Server-reflexive candidates carry the mDNS name in the related address (`agent/mod.rs:575`, same rule).
- After permission, the host candidate uses the real address, as in Chrome.
- `getStats` `local-candidate` entries show the same address as the candidate event. Step 3a tests the SDP, the candidate events and the stats for leaks.
- With `BARE_PROXY` set, Bare makes no UDP socket. It gathers only relay candidates over TURN TCP or TLS, through the proxy with `CONNECT` (step 3b). Before step 3b, ICE with a proxy set gathers nothing and the call fails.

### Echo cancellation when the system has none

First target: none. If the default source is not an echo-cancel source, the call page shows a note: "Use headphones: no echo cancellation."

Later, a separate note: in-process AEC through `libspa-aec-webrtc.so` (both machines have it). It is not a plain C call: Bare must get the interface through `spa_handle_factory_enum`, `get_size`, `init` and `get_interface`, give it a `spa_dict` and an audio format, and feed it playback and capture frames that are aligned in time. It also loads `libstdc++`. We check that it works with no PipeWire daemon support objects before we plan it.

### Devices and permission

- Devices come from the `pa_context` list calls. Monitor sources (`*.monitor`, class monitor) are left out of the input list: they record the speakers, not the microphone. arjun-e16 has `echo-cancel-sink.monitor` and an offstage monitor.
- Ids are an HMAC of the device name with a key per profile and origin, so a site cannot track the user across sites with them.
- Before permission: `enumerateDevices` gives one default input and one default output, with empty labels.
- Permission: a prompt in the shell, per origin, only in a secure context, only from a top-level page or a frame that the top-level page allows (`allow="microphone"`). The answer is stored in `permissions.bin`. `navigator.permissions.query({name: "microphone"})` returns the stored state, and the status object fires `change`. Today it always returns `"prompt"` (`browser_notification.rs`, `state`). The tab shows a microphone mark while a track is live. A navigation, a closed tab or a revoke stops every track of that page at once, and closes the sockets of its connections.
- `bare-drive` has a policy flag to allow or deny without a prompt, for tests.
- Sandbox: all pages share one Landlock and seccomp process (`crates/bare/src/sandbox.rs`). UDP sockets, `libopus` and `libpulse` join that process. This is the trust model of Bare today, and this design does not change it.

### Network

- UDP and TCP sockets on the call thread. Seccomp denies no socket call that we need, and Landlock limits only files (checked in `crates/os/src/sandbox.rs`).
- TURN over UDP: `rtc-turn` client, sans-IO, driven by the call thread. Bare writes the allocation, permission and channel refresh loop, as in the `rtc` example `trickle-ice-relay`.
- TURN over TCP and TLS: the `rtc-turn` client takes whole STUN and ChannelData messages (`client/mod.rs`). Bare writes the stream framer (RFC 8656: the length field, ChannelData padding to 4 bytes). Tests: a message split over reads, two messages in one read.
- TURN over TLS (`turns:`) goes through `bare-tls`, not the `rustls` option of `rtc-turn`. `bare-tls` sends ALPN `http/1.1` today (`crates/tls/src/hello.rs`). A `turns:` connection needs the ALPN to be set by the caller: none, or `stun.turn`. Tests: a bad certificate is refused, and a call works with TLS on port 443 only.
- DTLS: a new ECDSA P-256 certificate per `RTCPeerConnection` (made by `ring` through `rcgen`). The remote fingerprint in the SDP is always checked.

### JS objects

- `RTCPeerConnection`, `RTCRtpTransceiver`, `RTCRtpSender`, `RTCRtpReceiver`, `RTCDataChannel`, `RTCIceCandidate`, `RTCSessionDescription`, `MediaStream`, `MediaStreamTrack`, `navigator.mediaDevices`, `AudioContext` and its nodes. Each is a host object with a handle. Its state lives on the call thread. The JS side keeps only what the spec says JS can read at once (`signalingState`, `localDescription`), updated by the event tasks.
- `createOffer` accepts the old options `offerToReceiveAudio` and `offerToReceiveVideo`: they add a receive-only transceiver.
- `HTMLMediaElement.srcObject` takes a `MediaStream`. Today `browser_media.rs` throws a `TypeError` for any value that is not `null`. The element adds its gain to the mixer (0 when muted). `setSinkId` is on `HTMLMediaElement.prototype`.
- Not exposed in the first version: `createEncodedStreams`, `RTCRtpScriptTransform`, `AudioWorklet`, `setHeaderExtensionsToNegotiate`.
- The startup probe of Teams reads `navigator.mediaDevices.getUserMedia` once, when the bundle starts. So with the flag on, `getUserMedia` exists from step 2 on. Until step 5 it rejects with `NotAllowedError`.
- A flag keeps all of this off until step 11 passes: `BARE_WEBRTC=1`. Without the flag, Teams keeps its current behavior (the dialog), and no half-working call can start.

## Build steps

Each step has its own tests and progress file. Most steps are about 300 lines. The first live call comes at step 8, before the slow paths are built.

1. Crate `bare-rtc` on the vendored `rtc`: the call thread with `poll()`, the command and event messages, and a Rust test of two peers on loopback (the prototype as a test). Binary growth measured against the +4 MB limit. No JS.
2. JS signaling behind the flag: `RTCPeerConnection` offer, answer, `rollback`, transceivers, `addTrack`, `replaceTrack`, `setCodecPreferences`, `getCapabilities`, ICE events, `createDataChannel`, patches 1 and 2, `getUserMedia` that says no. Test: a local page connects two `RTCPeerConnection` objects in one Bare page and sends a data channel message. Then a trace of Teams with the flag on: the SDP edits, the H.264 check, the video probe, the header extension check.
3. 3a: gathering: the default-route host candidate, STUN, TURN over UDP, mDNS names, the `relay` policy. Test: an in-process TURN server (`rtc-turn` has a server module) with the direct path blocked by the test, and a leak test of SDP, events and stats. No daemon.
4. Devices and permission: `enumerateDevices`, `devicechange`, monitor sources left out, ids per origin, the shell prompt, `permissions.query` and `change`, revoke and teardown on navigation, the `bare-drive` policy flag.
5. Audio: `pa_threaded_mainloop`, capture and playback in 10 ms frames with 20 ms buffers, the rings, `getUserMedia({audio})`. Test: the delay from playback to capture on a loopback device.
6. 6a: `libopus` through `dlopen`: encode with DTX, decode, RTP send and receive, a fixed 60 ms jitter buffer.
7. 7a: `AudioContext` minimum and graph folding: `createMediaStreamSource`, `GainNode`, `createMediaStreamDestination`, `destination`, `srcObject` with gain, buffer sources, `resume`, `suspend`, `close`.
8. First live call: a private 1:1 Teams audio call between Bare on arjun-e16 and Teams on a phone, with the flag on, on a network where UDP works.
9. 3b: TURN over TCP and TLS: the stream framer, the ALPN option in `bare-tls`, the handshake on a network worker, `CONNECT` through `BARE_PROXY`.
10. 6b and 7b: the adaptive jitter buffer, PLC (decode with no packet) for lost frames, lazy analysers, `getStats` with the fields Teams reads.
11. Offline call test: a local page runs the same call order as Teams (offer from the remote, an edited local SDP, codec preferences, answer, trickle ICE through TURN over TLS). Bare to Bare, with 5% packet loss and 40 ms jitter added by the test relay. It checks that audio arrives, that DTX stops packets in silence, and that `getStats` fields move. Then a second live call, and the flag goes away.
12. Measure (below), then decide on the `bare-tls` crypto provider.

## How we measure

- A 5 minute 1:1 audio call, 3 runs, Bare against Chrome on the same call: CPU instructions of the process (`perf stat`), CPU time, peak PSS, binary size.
- Mouth-to-ear delay: a tone into the far side, the time until it comes out (loopback cable or a virtual device pair).
- Idle cost: Bare with no call, before and after the change, on the cost rows. The new code must not raise idle memory or start-up instructions. Hypothesis: code that never runs adds no resident memory, because its pages are never read. To verify with the cost rows.
- Silence: the share of frames that DTX skips in a real call.
- Wakeups: wakeups per second of the call thread and the PulseAudio thread (`perf stat -e context-switches` or `/proc/<pid>/task/*/status`). `instructions:u` leaves out the kernel work of the sockets, so we also give CPU time.

## Risks

- Teams may change the bundle. The gate and the API list come from one build of 2026-12-23.
- Teams may need video capabilities to place an audio call (item 9 above). Step 2 checks it.
- Teams may make an SDP edit that we cannot apply (patch 1). Then the call fails with `InvalidModificationError`. Step 2 finds these edits before any audio work.
- Patches to the vendored `rtc` must be carried to each new `rtc` release. We keep them few and each one tested.
- The Chrome user agent of Bare (`Chrome/155.0.0.0`, `browser_web.rs`) may send Teams down Chromium-only paths. Step 2 traces the paths that Teams takes.
- Windows: the core and the call thread are OS-independent. The audio thread and device list need WASAPI, and Opus loading needs a Windows library path (`bare_os` `dlopen` returns `None` off Linux today). Out of scope for the first target.

## Questions for the owner

1. Core `rtc` with `ring`, vendored with a small patch set (edited local SDP, video with no codecs)?
2. Binary growth: a limit of +4 MB on the 24.0 MB binary for step 1?
3. One call thread with `poll()` for all calls, and PulseAudio's own thread for audio?
4. Echo: the default devices only in the first target (no in-process AEC), with a "use headphones" note when the default is not an echo-cancel device?
5. With `BARE_PROXY` set: no UDP, relay over TCP or TLS through the proxy only?
6. The flag `BARE_WEBRTC=1` until the offline test and the second live call pass?

## Change log

- Draft 1 (#1389): recommended `str0m`, echo cancellation through `pactl load-module`.
- Draft 2: council round 1 (Opus 6/10, GPT 5/10, Gemini 6/10). Changed: `rtc` measured and chosen; `pactl` removed (the sandbox denies `execve`); TURN over TLS, `rollback`, data channel probes, capabilities and stats fields added; IP privacy rule; one call thread; the flag; an offline test step; the "work we remove" list.
- Draft 3: council round 2 (Opus 7/10, GPT 7/10, Gemini 7.5/10). Changed: a vendored `rtc` with patches for edited local SDP and video with no codecs; one `poll()` on the call thread, blocking setup on network workers; `pa_threaded_mainloop` with 20 ms buffers instead of an audio thread and `pa_simple`; Opus DTX decides silence (no energy gate); the remote audio chain of Teams and graph folding into gains; analysers sized on demand; monitor sources left out; `permissions.query`; mDNS rule fixed to one IPv4 host candidate; `BARE_PROXY` rule; TURN stream framing and ALPN; SPA AEC moved to a later note; the RTCP interceptor cost measured; the first live call moved to step 8.
