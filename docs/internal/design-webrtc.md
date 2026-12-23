# Design: WebRTC for Teams calls

Status: draft 4, for the owner's review. Council rounds 1 to 3 reviewed drafts 1 to 3. No browser code is built yet. Two prototypes are built and measured (`tools/webrtc-proto/`).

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
| `setCodecPreferences` (9), `RTCRtpReceiver.getCapabilities` and `RTCRtpSender.getCapabilities` (26 for `getCapabilities`)                                                                   | codec order         | yes            |
| `createDataChannel` (4): `"main-channel"` on the call connection, `"probe"` (reconnect probe), `"local-ip-hydra-player-ice-candidates"` (address collector)                              | call and probes     | yes            |
| `getStats` (45): `inbound-rtp` with `audioLevel`, `totalAudioEnergy` (9), `jitterBufferDelay` (23), `concealedSamples`; `outbound-rtp`; `candidate-pair` through `selectedCandidatePairId` | quality             | yes            |
| ICE servers: `turn:` UDP and TCP, `turns:` (2), `iceServerTransport:"udp,tcp,tls"`, `iceTransportPolicy` (13)                                                                              | relay               | yes            |
| Opus with `enforceOpusFmtp:{usedtx:1}` (no `useinbandfec` in the bundle)                                                                                                                  | audio               | yes            |
| `navigator.mediaDevices`: `getUserMedia`, `enumerateDevices` (41), `devicechange`; `HTMLAudioElement.prototype.setSinkId` (12); `navigator.permissions.query`                             | devices             | yes            |
| `AudioContext` (45): `{sampleRate}` option (48e3, 5e4 and others), `createMediaStreamSource` (6), `createAnalyser` (5, `fftSize=32768`), `createMediaStreamDestination` (4), gain, buffer sources, `setSinkId` | meters, tones, new renderer | after the first call |
| `AudioWorkletNode` (4): `decoder-worklet-processor`, `encodedStreamsTimer`, `encodedStreamsRenderer`, a watermark node; `wasmvqe` when the server config turns it on                         | encoded-stream path | no (see below) |
| `createEncodedStreams` (6), `RTCRtpScriptTransform` (2)                                                                                                                                    | encoded-stream path | no             |
| `H264` (69), `simulcast` (64), `transport-cc` (8), `VideoFrame` (4)                                                                                                                        | video               | no             |

The worklets belong to the encoded-stream path. The bundle sets `useInsertableStreams:!1` by default. Hypothesis: when `createEncodedStreams` and `RTCRtpScriptTransform` do not exist, Teams takes the plain path, and no worklet is needed. Step 2 checks it.

How Teams plays remote audio. The bundle has two renderers, and the default picks the old one (`webrtcEnableNewAudioRenderer:!1`, `speakerGainLevel:0`):

- Old renderer (default): `this.audio.srcObject = stream`. The `<audio>` element alone plays the call. So the first audible call needs only `srcObject`, and no `AudioContext`.
- New renderer (when the server config turns it on): a muted `<audio>` element holds the stream, and `createMediaStreamSource` → `GainNode` → `context.destination` plays it. A `createMediaStreamDestination` stream is only the reference signal for echo cancellation (`setAecRefStream`). It must not be played, or the call plays twice.

Step 2 logs which renderer the server config picks.

Teams edits its own SDP before `setLocalDescription` (`sdpTransform.toLocal`). The edits that we found: it adds `CN/48000` when the offer has no comfort noise codec (`bL`, unless `disableAddComfortNoiseFB`), and it removes `a=rtcp-rsize` (`removeRtcpRsizeFromLocalSdp:!0` in the Chromium settings). `enforceOpusFmtp` edits only the remote SDP.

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
- The rows are not quite like for like: the `rtc` rows ran with no interceptors (no RTCP), and `str0m` sends RTCP reports by default. The draft 3 rows close that gap. `RTCP=1` adds the default `rtc` interceptors (NACK, TWCC, RTCP reports). Run on archMachine at a load average under 1.7, 3 runs. The rerun without RTCP is 5% above the first row, with the same code path and a binary that now also links the interceptors (hypothesis: code layout). With RTCP, `rtc` costs 3.6M per second against 4.7M for `str0m`, so `rtc` stays the cheaper core. Two gaps stay: `RTCP=1` also turns on NACK and TWCC, which the design does not use (so the design costs less than that row); and `str0m-loop` runs in frame mode (packetizing and reordering), while `rtc-loop` sends raw RTP. The choice of `rtc` also rests on its API (signaling, TURN), not only on the numbers.

## Design

### Core: `rtc` 0.21.5 with `ring`, with a small patch set

Chosen because it measured cheapest, and because it has the API Teams calls: offer and answer as separate steps, `rollback`, `setCodecPreferences`, capabilities, `replaceTrack`, `getStats`, data channels, ICE restart, and a sans-IO TURN client (`rtc-turn`) that already drives its own allocation, permission and channel refresh timers. With `str0m` we would write our own `RTCPeerConnection` signaling state, SDP layer and TURN client. Its README says it is "deliberately not a standard `RTCPeerConnection` API".

What `rtc` does not do, so Bare writes it: candidate gathering (the README: it "does no candidate gathering"), the sockets, the name lookup for ICE servers, and the stream framing for TURN over TCP and TLS.

Bare keeps the `rtc` crates in `vendor/rtc` through `[patch.crates-io]`, with one file that lists each patch and why. Each patch is small and has a test. The patches:

1. **Edited local descriptions.** `setLocalDescription` rejects any SDP that is not the exact string from `createOffer` or `createAnswer` (`peer_connection/internal.rs:595, 613, 651`). The patch parses the page's SDP and compares it with the last offer field by field. It applies the changes that we support: codec removal and order, `a=fmtp` parameters, `b=` lines, `rtcp-fb` removal, `a=rtcp-rsize` removal, header extension removal. Any other change gives `InvalidModificationError`. Bare offers `CN/48000` in its own offer, so the Teams edit `bL` finds it and adds nothing. A received CN packet is decoded as silence. Step 2 logs every edit that Teams makes on a real start, before we fix the list.
2. **Video with no codecs.** An offer with a video sender and no video codec fails with `ErrSenderWithNoCodecs` (`sdp/mod.rs:700`). The patch writes such a section as rejected (`m=video 0`).

No patch for the DTLS certificate. `rtc` makes a certificate in the `RTCPeerConnection` constructor (`internal.rs:151`) unless the configuration gives one. Bare gives one: one ECDSA P-256 certificate per origin, made on the first use in the process and kept in memory until exit. Teams makes probe connections that close at once; they pay no key generation. A certificate never crosses origins, so it cannot link a user across sites. Chrome makes one per connection. This is cheaper and gives the same privacy across sites. Inside one origin, the connections of one run share a fingerprint (the site knows the user then anyway).

Binary size. Stripped `rtc-loop` minus `base-loop`, archMachine, `RTCP=1`, 3 runs of 30 s:

| Build profile | Growth | Instructions, 30 s | Peak |
| --- | --- | --- | --- |
| Bare's release profile (no LTO) | +5.0 MB | 115.3M, 115.4M, 115.8M | 6.6 MiB |
| fat LTO, `codegen-units=1`, `opt-level=3` | +3.9 MB | 97.7M, 97.8M, 97.7M | 6.2 MiB |
| fat LTO, `codegen-units=1`, `opt-level="s"` | +3.0 MB | 108.0M, 108.1M, 107.9M | 5.4 MiB |

The Bare binary is 24.0 MB, so the growth is 12% to 21%. LTO works on the whole binary, not on one crate. Bare's release profile has no LTO today, so step 1 sets its limit at +5.0 MB. Fat LTO on the whole Bare binary is a separate question for the owner: in this prototype it removed 1.1 MB and 15% of the instructions.

Later, to remove `ring` (to verify): `rtc` takes a crypto provider through a trait (`RTCCryptoProvider`). A provider on `bare-tls` needs a constant-time P-256 signer first (`crates/tls/src/ecc.rs` is variable time and has no signer). `rtc-dtls` also uses `rustls` verifiers (`crypto/mod.rs`), so removing `rustls` is not small. We do this only if the size forces it.

### Threads: one call thread, and PulseAudio's own thread for audio

- The page thread never sees a media packet. JS holds handles. Commands go to the call thread as messages. Events come back as tasks on the page queue, as `WebSocket` events do.
- One call thread per process owns all `RTCPeerConnection` cores, all UDP and TCP sockets, the TLS state of `turns:` connections, Opus, SRTP, the jitter buffers and the mixer. It blocks in one `poll()` call on all its sockets and one wake socket, with the timeout set to the next timer of any core, including the `rtc-turn` refresh timers. It does not spin. `rustix::event::poll` is already in the tree (`crates/window/src/wayland.rs`). `decisions.md` says "not a poll loop": that rule is about an async runtime and busy waiting. One blocking `poll()` is the smallest way to wait on more than one socket, and it adds no dependency.
- No blocking call runs on the call thread. Name lookups for ICE servers and TCP connects run as one job on the existing network workers (`Client::spawn`). The job gives back a numeric address or a connected socket. The `rtc-turn` client gets the numeric address, so its own `lookup_host` (`client/mod.rs:217`) never runs.
- Audio uses the `pa_threaded_mainloop` of `libpulse.so`, not a thread of our own and not `pa_simple`. PulseAudio calls our read and write callbacks on its thread. The callbacks only copy 20 ms frames into or out of two fixed rings, and write one byte to the wake socket per capture frame. The call thread fills the playback ring on the same wake. No allocation per frame. 20 ms frames match Opus, so the call thread wakes 50 times a second for audio, not 200. The device list uses the same `pa_context`.
- Buffer sizes are set on each stream (`pa_buffer_attr`: `fragsize` and `tlength` of 20 ms, with `PA_STREAM_ADJUST_LATENCY`). Both machines set the PipeWire default to 2 s (`pulse.default.tlength = 96000/48000` in `pipewire-pulse.conf`), and `audio_out.rs` passes no attributes today. Step 5 measures the delay.
- When the microphone track is muted, the capture stream is corked, and the playback stream is the clock.
- The code stays cold. Nothing starts until a page makes its first `RTCPeerConnection` or calls `getUserMedia`. The call thread and the PulseAudio context end 30 s after the last call ends.

### Work we remove

Each item takes a whole kind of work away. A usual browser does that work.

1. **Silence costs no send work.** Teams sets `usedtx=1`. The encoder runs with `OPUS_SET_DTX(1)`, so Opus keeps its own voice detection and comfort noise state. When Opus gives a DTX frame (2 bytes or less), the call thread sends no RTP packet, and the RTP timestamp still moves on. We do not add our own energy gate: it would cut the start of words. Our probe: 100 digital-silence frames gave a real packet on frames 1–10, then one every 21 frames.
2. **A muted track runs no encoder.** The capture stream is corked. The call thread sends one cached Opus DTX packet every 400 ms, as Opus does in silence, so the far side sees a live stream. No capture, no encode.
3. **No render thread for `AudioContext`.** A usual browser pulls 128-frame blocks through every node on a render thread. Bare reduces the graph to one gain per source and output when JS connects nodes, and the mixer on the call thread applies the gains. A muted `<audio>` element gives gain 0. A `MediaStreamDestination` is a tap, not an output: nothing from it is played unless an element plays its stream. A graph that does not fold (a node type we do not have) gives a `NotSupportedError` when it is connected. The context reports the `sampleRate` that the page asked for; the analysers resample on read. This comes after the first call (old renderer default).
4. **Analysers cost nothing until read.** An `AnalyserNode` gets a history ring of its own `fftSize` (Teams asks for 32,768 samples) when it is made. `getFloatTimeDomainData` and `getByteTimeDomainData` only copy from the ring; Teams reads the level this way. The FFT runs only for `getByteFrequencyData` and `getFloatFrequencyData`.
5. **One playback stream.** All remote tracks and all tones mix on the call thread into one PulseAudio stream.
6. **Echo cancellation that the system already does.** See "Echo cancellation". Bare never loads a module and never changes the default device.
7. **Stats on demand.** The call thread keeps counters in a fixed struct per stream. `getStats` asks for one snapshot, and the JS objects are built then. `rtc` keeps the fields that it can count. The fields that it leaves to the app (`audioLevel`, `totalAudioEnergy`, `concealedSamples`, `silentConcealedSamples`, jitter buffer delay) have a `pub(crate)` setter (`statistics/accumulator/mod.rs:905`), so Bare adds them itself when it builds the JS objects, from sums that the decoder and mixer keep per frame.
8. **No mDNS.** A usual browser hides host addresses behind mDNS names. That needs a socket on port 5353, a responder and a lookup for each remote `.local` name. Bare gathers no host candidate before permission instead (see "IP privacy"). No mDNS socket, no responder, no query. Remote `.local` candidates are ignored.
9. **Few candidates.** With `iceTransportPolicy: "relay"`, Bare gathers only relay candidates: no interface list, no STUN. Otherwise Bare gathers at most one IPv4 host candidate on the default-route interface (after permission), plus server-reflexive and relay candidates. No Docker or VPN bridges.
10. **No SCTP until a data channel is made.** Teams makes `"main-channel"` on the call connection, so a call pays for it. A probe connection that makes no channel does not.
11. **No video code paths** in the first version. `getCapabilities("video")` returns no codecs, and a video section is rejected (patch 2). Hypothesis: Teams accepts that and keeps audio. Step 2 checks it.
12. **RTCP reports only.** We register only the RTCP sender and receiver report interceptors. No NACK: `configure_nack` registers feedback for video only. No TWCC and no simulcast header extensions without video.
13. **Opus at the cheapest setting that keeps quality**: 20 ms frames, complexity 5 or 10. The complexity also changes how often DTX stops packets: on −50 dBFS noise, complexity 5 sent 258 of 500 frames and complexity 10 sent all 500 (council probe, round 3). Step 6 measures CPU, quality and the DTX share for both.

### IP privacy

- Before the user allows the microphone, Bare gathers no host candidate. Server-reflexive and relay candidates carry `0.0.0.0` port 9 as the related address (RFC 8839 §5.1). `rtc-ice` does that for server-reflexive candidates (`candidate/mod.rs:345`). Bare makes the relay candidates itself, so it sets the related address of each one. Hypothesis: the Teams probes need only server-reflexive or relay candidates. Step 2 checks it.
- After permission, Bare adds one host candidate with the real default-route IPv4 address, as Chrome does.
- `getStats` `local-candidate` entries show the same addresses as the candidate events. Step 3 tests the SDP, the candidate events and the stats for leaks, with a real interface address.
- Address filter: Bare refuses ICE servers and remote candidates with loopback, link-local (`169.254.0.0/16`, `fe80::/10`), unspecified and multicast addresses, and private addresses (RFC 1918, `fc00::/7`) before permission. So a page cannot use WebRTC to probe the local network or a cloud metadata address. `rtc` has `SettingEngineBuilder::with_ip_filter` for local interfaces. Bare checks remote addresses in `addIceCandidate` and in the ICE server list.
- With `BARE_PROXY` set, Bare makes no UDP socket and does no name lookup of its own. It gathers only relay candidates over TURN TCP or TLS, through the proxy with `CONNECT host:port`, as `crates/net/src/http.rs` does. The `rtc-turn` client gets a placeholder numeric address for the tunnel. Before step 9, ICE with a proxy set gathers nothing and the call fails.

### Echo cancellation

Bare opens the default source and sink, or the devices that the page picks. It checks if they are one echo-cancel pair: PipeWire gives both nodes of `libpipewire-module-echo-cancel` the same `node.link-group` property (arjun-e16: `echo-cancel-3486971-29` on `echo-cancel-source` and `echo-cancel-sink`).

- If the source and the sink have the same link group, the system cancels echo. Bare pays nothing.
- If the page asks for the default input, and the default sink is in a link group that also has a source, Bare uses that source. This is not what Chrome does. On arjun-e16 today the default sink is `echo-cancel-sink` but the default source is the raw USB microphone (`alsa_input.usb-Generic_AB13X…`), so Chrome would record with no echo cancellation. A device id from the page always wins.
- Else the call page shows a note: "Use headphones: no echo cancellation."

Later, a separate note: in-process AEC through `libspa-aec-webrtc.so` (both machines have it). It needs `spa_handle_factory_enum`, `get_size`, `init`, `get_interface`, a `spa_dict`, an audio format, playback and capture frames that are aligned in time, and `libstdc++`. We check that it works with no PipeWire daemon support objects before we plan it.

### Devices and permission

- Devices come from the `pa_context` list calls. Monitor sources (`monitor_of_sink` set) are left out of the input list: they record the speakers. arjun-e16 has `echo-cancel-sink.monitor`, an offstage monitor and others.
- Capture streams open with `PA_STREAM_DONT_MOVE`. If the user's audio settings move or remove the source, the stream fails, and the track ends (`ended` event). A stream can never move to a monitor source. Teams handles `ended` and `devicechange`.
- Ids are an HMAC of the device name with a key per profile and origin, so a site cannot track the user across sites with them.
- Before permission: `enumerateDevices` gives one default input and one default output, with empty labels.
- Permission: a prompt in the shell, per origin, only in a secure context, only from a top-level page or a frame that the top-level page allows (`allow="microphone"`). The answer is stored in `permissions.bin`. `navigator.permissions.query({name: "microphone"})` returns the stored state, and the status object fires `change`. Today it always returns `"prompt"` (`browser_notification.rs`, `state`). The tab shows a microphone mark while a track is live. A navigation, a closed tab or a revoke stops every track of that page at once, drops the frames in the rings and closes the sockets of its connections.
- `bare-drive` has a policy flag to allow or deny without a prompt, for tests.
- Sandbox: all pages share one Landlock and seccomp process (`crates/bare/src/sandbox.rs`). UDP sockets, `libopus` and `libpulse` join that process. This is the trust model of Bare today, and this design does not change it. `audio_out.rs` already plays through `libpulse-simple` under the sandbox. Step 5 tests capture with the sandbox on.

### Network

- UDP and TCP sockets on the call thread, non-blocking, in the one `poll()`. Seccomp denies no socket call that we need, and Landlock limits only files (`crates/os/src/sandbox.rs`).
- TURN over UDP: the `rtc-turn` client, sans-IO. Its own timers drive allocation, permission and channel refresh. The call thread only gives it packets and deadlines.
- TURN over TCP and TLS: the `rtc-turn` client takes whole STUN and ChannelData messages. Bare writes the stream framer (RFC 8656: the length field, ChannelData padding to 4 bytes). Tests: a message split over reads, two messages in one read.
- TURN over TLS (`turns:`) uses `rustls`, which `rtc-dtls` already links with its `ring` provider (`rtc-dtls` feature `crypto-ring` turns on `rustls/ring`). `rustls` is sans-IO (`read_tls`, `process_new_packets`, `write_tls`), so the TLS state lives on the call thread with the non-blocking socket, and no thread is added. `bare-tls` stays as it is: it does not support non-blocking sockets (`crates/tls/src/record.rs:52`). The root certificates come from the same system trust store that `bare-tls` reads. ALPN is not sent (or `stun.turn`). Tests: a bad certificate is refused, and a call works with TLS on port 443 only.
- DTLS: the certificate per origin (above). The remote fingerprint in the SDP is always checked.

### JS objects

- `RTCPeerConnection`, `RTCRtpTransceiver`, `RTCRtpSender`, `RTCRtpReceiver`, `RTCDataChannel`, `RTCIceCandidate`, `RTCSessionDescription`, `MediaStream`, `MediaStreamTrack`, `navigator.mediaDevices`. Later `AudioContext` and its nodes. Each is a host object with a handle. Its state lives on the call thread. The JS side keeps only what the spec says JS can read at once (`signalingState`, `localDescription`), updated by the event tasks.
- `createOffer` accepts the old options `offerToReceiveAudio` and `offerToReceiveVideo`: they add a receive-only transceiver.
- `HTMLMediaElement.srcObject` takes a `MediaStream`. Today `browser_media.rs` throws a `TypeError` for any value that is not `null`. The element adds its volume to the mixer (0 when muted). `setSinkId` is on `HTMLMediaElement.prototype`.
- Not exposed in the first version: `createEncodedStreams`, `RTCRtpScriptTransform`, `AudioWorklet`, `setHeaderExtensionsToNegotiate`.
- The startup probe of Teams reads `navigator.mediaDevices.getUserMedia` once, when the bundle starts. So with the flag on, `getUserMedia` exists from step 2 on. Until step 5 it rejects with `NotAllowedError`.
- A flag keeps all of this off until the last test passes: `BARE_WEBRTC=1`. Without the flag, Teams keeps its current behavior (the dialog), and no half-working call can start.

## Build steps

Each step has its own tests and progress file. Most steps are about 300 lines. The first live call comes at step 7, before the slow paths are built.

1. Crate `bare-rtc` on the vendored `rtc`: the call thread with `poll()`, the command and event messages, the certificate per origin, and a Rust test of two peers on loopback (the prototype as a test). Binary growth measured against the limit. No JS.
2. JS signaling behind the flag: `RTCPeerConnection` offer, answer, `rollback`, transceivers, `addTrack`, `replaceTrack`, `setCodecPreferences`, both `getCapabilities`, ICE events, `createDataChannel`, patches 1 and 2, a loopback host candidate for tests only, basic `getStats` from the counters of `rtc`, a `getUserMedia` that says no. Test: a local page connects two `RTCPeerConnection` objects in one Bare page and sends a data channel message. Then a trace of Teams with the flag on: the SDP edits, the renderer, the H.264 check, the video probe, the header extension check, the probes before permission.
3. Gathering: STUN, TURN over UDP, the host candidate after permission, the related-address rule, the address filter, the `relay` policy. Test: an in-process TURN server (`rtc-turn` has a server module) with the direct path blocked by the test, and a leak test of SDP, events and stats. No daemon.
4. Devices and permission: `enumerateDevices`, `devicechange`, monitor sources left out, `PA_STREAM_DONT_MOVE`, the link-group check, ids per origin, the shell prompt, `permissions.query` and `change`, revoke and teardown, the `bare-drive` policy flag.
5. Audio: `pa_threaded_mainloop`, 20 ms frames and buffers, the rings, cork on mute, `getUserMedia({audio})`, with the sandbox on. Test: the delay from playback to capture on a loopback device.
6. Opus and media: `libopus` through `dlopen`, DTX, the cached DTX packet on mute, CN as silence, decode, RTP send and receive, a fixed 60 ms jitter buffer, `srcObject` playback. Test: an offline audio call, Bare page to Bare page, with a tone each way.
7. First live call: a private 1:1 Teams audio call between Bare on arjun-e16 and Teams on a phone, with the flag on, on a network where UDP works.
8. TURN over TCP and TLS: the stream framer, `rustls` on the call thread, connects on a network worker, `CONNECT` through `BARE_PROXY`.
9. The adaptive jitter buffer, PLC (decode with no packet) for lost frames, the stats fields that Bare adds.
10. `AudioContext` with graph folding, lazy analysers, `setSinkId` on the context (the new renderer).
11. Offline call test: a local page runs the same call order as Teams (offer from the remote, an edited local SDP, codec preferences, answer, trickle ICE through TURN over TLS). Bare to Bare, with 5% packet loss and 40 ms jitter added by the test relay. It checks that audio arrives, that DTX stops packets in silence, and that `getStats` fields move. Then a second live call, and the flag goes away.
12. Measure (below), then decide on the crypto provider.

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
- Patches to the vendored `rtc` must be carried to each new `rtc` release. We keep them few (two) and each one tested.
- The server config of Teams can turn on the new renderer, the H.264 check or `wasmvqe`. Step 2 logs the values that the live config sets.
- The link-group choice of the echo-cancel source differs from Chrome. A user who wants the raw microphone picks it in Teams, and the page's device id wins.
- The Chrome user agent of Bare (`Chrome/155.0.0.0`, `browser_web.rs`) may send Teams down Chromium-only paths. Step 2 traces the paths that Teams takes.
- Windows: the core and the call thread are OS-independent. The audio thread and device list need WASAPI, and Opus loading needs a Windows library path (`bare_os` `dlopen` returns `None` off Linux today). Out of scope for the first target.

## Questions for the owner

1. Core `rtc` with `ring`, vendored with two patches (edited local SDP, video with no codecs)?
2. Binary growth: +5.0 MB limit for step 1 with today's profile? And a separate test of fat LTO on the whole Bare binary (in the prototype: -1.1 MB and -15% instructions)?
3. One call thread with `poll()` for all calls, PulseAudio's own thread for audio, and `rustls` on the call thread for `turns:`?
4. Echo: use the echo-cancel source that is linked to the default sink when the page asks for the default input (not what Chrome does)?
5. No mDNS: no host candidate before permission?
6. One DTLS certificate per origin per run, not one per connection?
7. With `BARE_PROXY` set: no UDP, no own name lookup, relay over TCP or TLS through the proxy only?
8. The flag `BARE_WEBRTC=1` until the offline test and the second live call pass?

## Change log

- Draft 1 (#1389): recommended `str0m`, echo cancellation through `pactl load-module`.
- Draft 2: council round 1 (Opus 6/10, GPT 5/10, Gemini 6/10). Changed: `rtc` measured and chosen; `pactl` removed (the sandbox denies `execve`); TURN over TLS, `rollback`, data channel probes, capabilities and stats fields added; IP privacy rule; one call thread; the flag; an offline test step; the "work we remove" list.
- Draft 3: council round 2 (Opus 7/10, GPT 7/10, Gemini 7.5/10). Changed: a vendored `rtc` with patches for edited local SDP and video with no codecs; one `poll()` on the call thread, blocking setup on network workers; `pa_threaded_mainloop` with 20 ms buffers instead of an audio thread and `pa_simple`; Opus DTX decides silence (no energy gate); the remote audio chain of Teams and graph folding into gains; analysers sized on demand; monitor sources left out; `permissions.query`; mDNS rule fixed to one IPv4 host candidate; `BARE_PROXY` rule; TURN stream framing and ALPN; SPA AEC moved to a later note; the RTCP interceptor cost measured; the first live call moved to step 8.
- Draft 4: council round 3 (Opus 7.5/10, GPT 7/10, Gemini 8/10). Changed: the old renderer (plain `srcObject`) is the default, so `AudioContext` moves after the first call; `CN/48000` offered natively and `rtcp-rsize` removal allowed; echo pair found by `node.link-group` (the draft 3 fact about the default source on arjun-e16 was wrong); mDNS removed: no host candidate before permission; related addresses of relay candidates hidden; an address filter against local network probes; no name lookup under `BARE_PROXY`; `turns:` through `rustls` on the call thread (`bare-tls` does not support non-blocking sockets); one DTLS certificate per origin; `PA_STREAM_DONT_MOVE`; 20 ms audio frames; cork on mute with a cached DTX packet; no FFT for time-domain reads; no NACK for audio; `rtc-turn` refresh timers used as they are; step order fixed (loopback candidate and basic stats in step 2, an offline audio test before the first live call).
