# Design: WebRTC for Teams calls

Status: draft 6, approved for step 1. Council rounds 1 to 5 and one outside review reviewed drafts 1 to 5. The owner's questions are decided (see "Decisions"). For current availability and test input, see “WAV microphone and default availability”. Prototype measurements are from `tools/webrtc-proto/`.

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

### Core: `rtc` 0.21.5 with `ring`, from crates.io

Chosen because it measured cheapest, and because it has the API Teams calls: offer and answer as separate steps, `rollback`, `setCodecPreferences`, capabilities, `replaceTrack`, `getStats`, data channels, ICE restart, and a sans-IO TURN client (`rtc-turn`) that already drives its own allocation, permission and channel refresh timers. With `str0m` we would write our own `RTCPeerConnection` signaling state, SDP layer and TURN client. Its README says it is "deliberately not a standard `RTCPeerConnection` API".

What `rtc` does not do, so Bare writes it: candidate gathering (the README: it "does no candidate gathering"), the sockets, the name lookup for ICE servers, and the stream framing for TURN over TCP and TLS.

Bare uses `rtc` from crates.io, with no patch. Two problems looked like they needed a patch. Neither does for now:

1. **Edited local descriptions.** `setLocalDescription` in `rtc` rejects any SDP that is not the exact string from `createOffer` or `createAnswer` (`peer_connection/internal.rs:595, 613, 651`). It only compares the strings. So Bare checks the page's edit itself, gives `rtc` its own original string, and keeps the page's edited text as `localDescription`. The far side gets the edited text from Teams anyway. Bare writes raw RTP, so it picks the send payload type itself. Allowed edits: codec removal and order, `a=fmtp` parameters, `b=` lines, `rtcp-fb` removal, `a=rtcp-rsize` removal, header extension removal, and an added `CN/48000`. Bare offers `CN/48000` itself, so the Teams edit `bL` adds nothing to an offer. In an answer to an offer with no CN, `bL` adds it: Bare accepts the line and never sends CN. A received CN packet is decoded as silence. For a codec edit in an answer, Bare calls `set_codec_preferences` and `create_answer` again. Any other edit gives `InvalidModificationError`. Bare keeps the two strings as one value, `(rtc_sdp, page_sdp)`, in each of the pending and the current local description slots. They move on the same transitions as in `rtc`: rollback clears the pending pair (`internal.rs:634-640`), and an answer moves the pending pair to current. Teams reads `localDescription.sdp` to build later offers, so the page's text must carry the candidates too. `rtc` adds gathered candidates only to its own string (`populate_local_candidates`). Bare adds each gathered `a=candidate` line, with the related-address rewrite, to the page's text in the media section of its `sdpMLineIndex`, before `a=end-of-candidates`. An ICE restart removes the old candidate lines.
2. **Video with no codecs.** An offer with a video sender and no video codec fails with `ErrSenderWithNoCodecs` (`sdp/mod.rs:700`). We vendor `rtc` with a patch only if the step 2 trace shows that Teams takes this path.

No certificate cache. `rtc` makes a certificate in the `RTCPeerConnection` constructor (`internal.rs:151`), and Bare lets it, as Chrome does. Measured: one loopback setup with two peers (two P-256 certificates, two ICE and DTLS handshakes, process start) costs 6.85M instructions in total (`SECS=0 perf stat`, archMachine). So one certificate costs less than 3.4M instructions. A cache would save less than that per probe connection and add shared state.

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
- Each loop of the call thread serves due audio first, then socket work. Step 8 records the longest loop, with a `turns:` handshake running. If it is longer than 5 ms, the handshake moves to a network worker, and the worker gives the connected `rustls` state to the call thread.
- No blocking call runs on the call thread. Name lookups for ICE servers and TCP connects run as one job on the existing network workers (`Client::spawn`). The job applies the address filter to the resolved address, then gives back a numeric address or a connected socket. The `rtc-turn` client gets the numeric address, so its own `lookup_host` (`client/mod.rs:217`) never runs.
- Audio uses the `pa_threaded_mainloop` of `libpulse.so`, not a thread of our own and not `pa_simple`. PulseAudio calls our read and write callbacks on its thread. The callbacks only copy samples into or out of two lock-free single-producer rings, and write one byte to the non-blocking wake socket. The capture callback writes the byte when the capture ring holds 20 ms or more. The playback callback writes it when the playback ring falls below its mark. All other `pa_context` and `pa_stream` calls (connect, cork, device list) run under `pa_threaded_mainloop_lock`. The callbacks already run with that lock held, so they never take it, and the media path never takes it. The call thread drains the wake socket fully on each wake. No allocation per frame. The device list uses the same `pa_context`.
- PulseAudio can give more or less than one fragment per read, and holes with no data (`stream.h`). The capture ring takes any sample count; a hole is silence. On each wake the call thread encodes every full 20 ms frame in the ring.
- The playback stream paces the mixer, muted or not. It opens with the capture stream and plays silence while there is no remote audio. Capture does not wait for it: the call thread encodes captured frames on any wake. 20 ms frames match Opus. Hypothesis: about 50 wakes a second; step 5 counts them.
- Clock drift: the microphone, the speaker and the far side's sender each have a clock. 100 ppm is 360 ms per hour, which fills or empties a 60 ms buffer in about 10 minutes. The call thread drops or adds one 20 ms frame during DTX silence when a buffer moves past its mark. DTX can be rare in a noisy room (complexity 10 sent 500 of 500 frames on -50 dBFS noise), so each buffer also has a hard limit: past it, the call thread drops or repeats one 20 ms frame at once, in speech too. No crossfade in the first build. Step 9 tests one hour of drift.
- Capture and encode are mono at 48 kHz (the USB microphone on arjun-e16 is `s16le 1ch`). The SDP still says `opus/48000/2`, as the Opus RTP format needs.
- Buffer sizes are set on each stream (`pa_buffer_attr`: `fragsize` and `tlength` of 20 ms, with `PA_STREAM_ADJUST_LATENCY`). Both machines set the PipeWire default to 2 s (`pulse.default.tlength = 96000/48000` in `pipewire-pulse.conf`), and `audio_out.rs` passes no attributes today. Step 5 measures the delay.
- When the microphone track is muted, the capture stream is corked.
- PulseAudio context lifetime: Teams sets `ondevicechange` and polls the device list (`pollingIntervalIdle:1e4`). While a page with microphone permission has a `devicechange` listener, Bare keeps one subscribed `pa_context` with a cached device list, and answers polls from the cache. The call thread is not kept for this.
- The code stays cold. Nothing starts until a page makes its first `RTCPeerConnection` or calls `getUserMedia`. The call thread ends 30 s after the last call ends. The PulseAudio context ends then too, unless the device-list rule above keeps it.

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
11. **No video code paths** in the first version. `getCapabilities("video")` returns no codecs, and a video section is rejected (see "Core", item 2). Hypothesis: Teams accepts that and keeps audio. Step 2 checks it.
12. **RTCP reports only.** We register only the RTCP sender and receiver report interceptors. No NACK: `configure_nack` registers feedback for video only. No TWCC and no simulcast header extensions without video.
13. **Opus at the cheapest setting that keeps quality**: 20 ms frames, complexity 5 or 10. The complexity also changes how often DTX stops packets: on −50 dBFS noise, complexity 5 sent 258 of 500 frames and complexity 10 sent all 500 (council probe, round 3). Step 6 measures CPU, quality and the DTX share for both.

### IP privacy

- Before the user allows the microphone, Bare gathers no host candidate. Server-reflexive and relay candidates show `0.0.0.0` port 9 as the related address (RFC 8839 §5.1). `rtc-ice` conceals the related address only when mDNS is on (`agent/mod.rs:566-576`), and its sends use the real base (`candidate/mod.rs:427`). So `rtc-ice` keeps the real address inside, and Bare rewrites the related address where the page can see it: the local SDP, the candidate events and `getStats`. Hypothesis: the Teams probes need only server-reflexive or relay candidates. Step 2 checks it.
- After permission, Bare adds one host candidate with the real default-route IPv4 address, as Chrome does.
- Step 3 tests the SDP, the candidate events and the stats for leaks, with a real interface address, and tests that the call still connects.
- Address filter: one check for every remote address: `a=candidate` lines in a remote SDP (`setRemoteDescription` adds them with no `addIceCandidate`; `peer_connection/mod.rs:1521`), `addIceCandidate`, and ICE server addresses after name lookup (so a name that resolves to a local address is caught). Refused always: loopback, link-local (`169.254.0.0/16`, `fe80::/10`), unspecified, multicast, and IPv4-mapped IPv6 forms of these. Dropped before permission: private ranges (RFC 1918, `100.64.0.0/10`, `fc00::/7`). They are not held: a call that starts before permission uses the server-reflexive or relay path. A bounded queue comes back only if the incoming-call fixture needs the LAN path. Refused candidate lines are removed from the remote SDP before Bare gives it to `set_remote_description`.
- `rtc-ice` also learns a remote address with no SDP or trickle: from the source of an authenticated inbound STUN request, it adds a peer-reflexive candidate (`agent/mod.rs:1755`). So the same filter runs where Bare gives an inbound packet and its remote address to `rtc`, for direct packets and for packets that `rtc-turn` takes out of a TURN Data indication or ChannelData message. A relay cannot inject a refused address. The loopback tests turn the filter off with a test-only switch.
- With the filter, a page cannot use WebRTC to probe the local network or a cloud metadata address.
- With `BARE_PROXY` set, Bare makes no UDP socket and does no name lookup of its own. It gathers only relay candidates over TURN TCP or TLS. A network worker connects to the proxy and sends `CONNECT <host>:<port>` with the real host name, as `crates/net/src/http.rs` does. Before permission, a literal private target is refused. The `rtc-turn` client gets a placeholder numeric address for the tunnel. Before step 8, ICE with a proxy set gathers nothing and the call fails.

### Echo cancellation

Bare opens the default source and sink, or the devices that the page picks. It checks if they are one echo-cancel pair: PipeWire gives both nodes of `libpipewire-module-echo-cancel` the same `node.link-group` property (arjun-e16: `echo-cancel-3486971-29` on `echo-cancel-source` and `echo-cancel-sink`).

- If the source and the sink have the same link group, the system cancels echo. Bare pays nothing.
- Monitor sources are left out before the match (`echo-cancel-sink.monitor` is in the same link group). A link group alone does not show which microphone feeds the pair, so Bare also reads the source outputs: the pair counts only when its capture stream (`echo-cancel-capture` on arjun-e16) reads the current default source.
- If the page asks for the default input, and the default sink is such a pair, Bare uses the pair's source. This is not what Chrome does. Bare substitutes only when the default source is a raw microphone. On arjun-e16 on 2026-12-23, both defaults are the pair (`echo-cancel-sink` and `echo-cancel-source`, `pactl info`), so Bare uses them as they are. A hot-plugged microphone can become the raw default again; then Chrome would record with no echo cancellation. A device id from the page always wins.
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
- TURN over TLS (`turns:`) uses `rustls`, which `rtc-dtls` already links with its `ring` provider (`rtc-dtls` feature `crypto-ring` turns on `rustls/ring`). `rustls` is sans-IO (`read_tls`, `process_new_packets`, `write_tls`), so the TLS state lives on the call thread with the non-blocking socket, and no thread is added. `bare-tls` stays as it is: it does not support non-blocking sockets (`crates/tls/src/record.rs:52`). The root certificates come from the system trust store, parsed by `bare-tls` (`trust_store.rs`), and handed to `rustls` as DER. The server name is the host of the `turns:` URL, or an IP address name for a literal. The `rustls` build has no `tls12` feature now (`cargo tree -e features -i rustls`: `ring`, `std`), so `turns:` would be TLS 1.3 only. Step 8 turns on `tls12` and measures the size again. ALPN is not sent (or `stun.turn`). Tests: a bad certificate is refused, and a call works with TLS on port 443 only.
- DTLS: the certificate per origin (above). The remote fingerprint in the SDP is always checked.

### JS objects

- `RTCPeerConnection`, `RTCRtpTransceiver`, `RTCRtpSender`, `RTCRtpReceiver`, `RTCDataChannel`, `RTCIceCandidate`, `RTCSessionDescription`, `MediaStream`, `MediaStreamTrack`, `navigator.mediaDevices`. Later `AudioContext` and its nodes. Each is a host object with a handle. Its state lives on the call thread. The JS side keeps only what the spec says JS can read at once (`signalingState`, `localDescription`), updated by the event tasks.
- `navigator.mediaDevices.getSupportedConstraints()` (Teams calls it in `toTrackConstraints`), `MediaStreamTrack.getSettings()` (`deviceId`, 28 uses), and an `RTCStatsReport` that is map-like (`forEach`, `values`, `get`), with `media-source` stats (`audioLevel`, `totalAudioEnergy`, `totalSamplesDuration`).
- `createOffer` accepts the old options `offerToReceiveAudio` and `offerToReceiveVideo`: they add a receive-only transceiver.
- `HTMLMediaElement.srcObject` takes a `MediaStream`. Today `browser_media.rs` throws a `TypeError` for any value that is not `null`. The element adds its volume to the mixer (0 when muted). `setSinkId` is on `HTMLMediaElement.prototype`.
- Not exposed in the first version: `createEncodedStreams`, `RTCRtpScriptTransform`, `AudioWorklet`, `setHeaderExtensionsToNegotiate`.
- The startup probe of Teams reads `navigator.mediaDevices.getUserMedia` once, when the bundle starts. So with the flag on, `getUserMedia` exists from step 2 on. Until step 5 it rejects with `NotAllowedError`.
- Bare loads the API on first use. Set `BARE_WEBRTC=0` to disable it. A real device requires an explicit grant for its origin.

## Build steps

Each step has its own tests and progress file. Most steps are about 300 lines. The first live call comes at step 7, before the slow paths are built.

0. Optional, by the owner: one normal Teams audio call in Chromium, with the `chrome://webrtc-internals` dump saved. It shows the created and the applied SDP, the candidates, the ICE configuration and the stats. Before it goes in the repo, TURN credentials, addresses and ICE passwords are removed. With it, step 2 checks only what is new in Bare.

1. Crate `bare-rtc` on `rtc` from crates.io: the call thread with `poll()`, the command and event messages, and a Rust test of two peers on loopback (the prototype as a test). The address filter at the `rtc` boundary. No JS.
2. JS signaling behind the flag: `RTCPeerConnection` offer, answer, `rollback`, transceivers, `addTrack`, `replaceTrack`, `setCodecPreferences`, both `getCapabilities`, ICE events, `createDataChannel`, the SDP edit check, a loopback host candidate for tests only, basic `getStats` from the counters of `rtc`, a `getUserMedia` that says no. `getSupportedConstraints`, `getSettings`. Tests: a local page connects two `RTCPeerConnection` objects in one Bare page and sends a data channel message; an offline fixture runs the Teams signaling order for an outgoing and an incoming call, with the edited SDP of both. Binary growth is measured here, when the code is reachable, against the limit. Then a trace of Teams with the flag on: the SDP edits, the renderer, the H.264 check, the video probe, the header extension check, the probes before permission (the address collector makes a connection with no ICE servers, so before permission it gets no candidate; the trace checks that Teams accepts that), the number of live connections, and every `AudioContext` construction and use (the calling bundle has 4 construction sites).
3. Gathering: STUN, TURN over UDP, the host candidate after permission, the related-address rule, the address filter, the `relay` policy. Test: an in-process TURN server (`rtc-turn` has a server module) with the direct path blocked by the test, and a leak test of SDP, events and stats. No daemon.
4. Devices and permission: `enumerateDevices`, `devicechange` with the cached list, monitor sources left out, `PA_STREAM_DONT_MOVE`, the echo pair check, ids per origin, the shell prompt, `permissions.query` and `change`, revoke and teardown, the `bare-drive` policy flag.
5. Audio: `pa_threaded_mainloop`, 20 ms frames and buffers, mono capture, the rings, playback as the clock, cork on mute, `getUserMedia({audio})`, with the sandbox on. Test: the delay from playback to capture on a loopback device.
6. Opus and media: `libopus` through `dlopen`, loaded lazily on first codec use as `ffmpeg()` is (`crates/media/src/lib.rs`). `getUserMedia` does not depend on it: it captures PCM, and a listen-only call never calls it. If the library or a symbol is missing, `RTCRtpSender.getCapabilities("audio")` and `RTCRtpReceiver.getCapabilities("audio")` list no Opus, and `createOffer` or `setRemoteDescription` fails. Also: DTX, the cached DTX packet on mute, CN as silence, decode, RTP send and receive, a fixed 60 ms jitter buffer, `srcObject` playback. Test: an offline audio call, Bare page to Bare page, with a tone each way.
7. First live call: a private 1:1 Teams audio call between Bare on arjun-e16 and Teams on a phone, with the flag on, on a network where UDP works.
8. TURN over TCP and TLS: the stream framer, `rustls` on the call thread with `tls12`, connects on a network worker, `CONNECT` through `BARE_PROXY`.
9. The adaptive jitter buffer, PLC (decode with no packet) for lost frames, drift correction with the hard limit and a one-hour drift test, the stats fields that Bare adds.
10. Only if the step 2 trace shows that Teams uses `AudioContext` for calls: `AudioContext` with graph folding, lazy analysers, `setSinkId` on the context (the new renderer).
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
- Teams may need video capabilities to place an audio call (item 11 above). Step 2 checks it.
- Teams may make an SDP edit that is not on the allowed list. Then the call fails with `InvalidModificationError`. Step 2 finds these edits before any audio work.
- If the step 2 trace needs the video patch, the vendored `rtc` must be carried to each new release.
- The server config of Teams can turn on the new renderer, the H.264 check or `wasmvqe`. Step 2 logs the values that the live config sets.
- The link-group choice of the echo-cancel source differs from Chrome. A user who wants the raw microphone picks it in Teams, and the page's device id wins.
- The Chrome user agent of Bare (`Chrome/155.0.0.0`, `browser_web.rs`) may send Teams down Chromium-only paths. Step 2 traces the paths that Teams takes.
- Windows: the core and the call thread are OS-independent. The audio thread and device list need WASAPI, and Opus loading needs a Windows library path (`bare_os` `dlopen` returns `None` off Linux today). Out of scope for the first target.

## Decisions

The owner asked the author to decide, after an outside review (Gemini Neon High), one council round (round 5) and the outside reviewer's answer to the council report. All agreed.

1. Core `rtc` with `ring` from crates.io, with no patch. The SDP edit check is in Bare.
2. Binary growth limit +5.0 MB, measured in step 2 with today's profile. Fat LTO on the whole Bare binary is a separate PR. It does not block this work.
3. One call thread with `poll()` for all calls, PulseAudio's own thread for audio, `rustls` on the call thread for `turns:`. Step 8 measures the longest loop.
4. Echo: the echo-cancel source linked to the default sink, only when the default source is a raw microphone. A device id from the page wins.
5. No mDNS. No host candidate before permission.
6. No DTLS certificate cache (measured above).
7. With `BARE_PROXY` set: no UDP, no own name lookup, relay over TCP or TLS through the proxy only. Bare cannot check the address that the proxy resolves; the proxy enforces its own destination policy.
8. The default and the opt-out are in “WAV microphone and default availability”. Live Teams checks remain open.
9. Step 0 stays optional. The owner may save a Chromium `webrtc-internals` dump. Step 2 does not wait for it.

## Change log

- Draft 1 (#1389): recommended `str0m`, echo cancellation through `pactl load-module`.
- Draft 2: council round 1 (Opus 6/10, GPT 5/10, Gemini 6/10). Changed: `rtc` measured and chosen; `pactl` removed (the sandbox denies `execve`); TURN over TLS, `rollback`, data channel probes, capabilities and stats fields added; IP privacy rule; one call thread; the flag; an offline test step; the "work we remove" list.
- Draft 3: council round 2 (Opus 7/10, GPT 7/10, Gemini 7.5/10). Changed: a vendored `rtc` with patches for edited local SDP and video with no codecs; one `poll()` on the call thread, blocking setup on network workers; `pa_threaded_mainloop` with 20 ms buffers instead of an audio thread and `pa_simple`; Opus DTX decides silence (no energy gate); the remote audio chain of Teams and graph folding into gains; analysers sized on demand; monitor sources left out; `permissions.query`; mDNS rule fixed to one IPv4 host candidate; `BARE_PROXY` rule; TURN stream framing and ALPN; SPA AEC moved to a later note; the RTCP interceptor cost measured; the first live call moved to step 8.
- Draft 4: council round 3 (Opus 7.5/10, GPT 7/10, Gemini 8/10). Changed: the old renderer (plain `srcObject`) is the default, so `AudioContext` moves after the first call; `CN/48000` offered natively and `rtcp-rsize` removal allowed; echo pair found by `node.link-group` (the draft 3 fact about the default source on arjun-e16 was wrong); mDNS removed: no host candidate before permission; related addresses of relay candidates hidden; an address filter against local network probes; no name lookup under `BARE_PROXY`; `turns:` through `rustls` on the call thread (`bare-tls` does not support non-blocking sockets); one DTLS certificate per origin; `PA_STREAM_DONT_MOVE`; 20 ms audio frames; cork on mute with a cached DTX packet; no FFT for time-domain reads; no NACK for audio; `rtc-turn` refresh timers used as they are; step order fixed (loopback candidate and basic stats in step 2, an offline audio test before the first live call).
- Draft 5: council round 4 (Opus 8/10, GPT 8/10, Gemini 8.5/10; all three: approve step 1). Changed: no vendored `rtc` (Bare checks SDP edits and gives `rtc` its own string); an added CN in an answer is accepted; the certificate cache is keyed by top-level site and frame origin and kept only if it pays; related addresses rewritten where the page sees them (`rtc-ice` conceals them only with mDNS); one address filter for SDP candidates, trickle candidates and resolved server addresses, with `100.64.0.0/10` and held private candidates; playback as the only clock, drift correction, partial PulseAudio reads, mono capture; the PulseAudio context kept for `devicechange` polls; the echo pair checked against the current default source; `rustls` `tls12`; `getSupportedConstraints`, `getSettings`, a map-like `RTCStatsReport`; an optional step 0 with a Chromium trace; binary growth measured in step 2.
- Draft 6: outside review (Gemini Neon High) and council round 5 (Opus 8.5/10, GPT 8/10, Gemini 8.5/10; all three: approve step 1). Changed: the owner's questions decided; no certificate cache (measured); private candidates dropped before permission, not held; the address filter also at the `rtc` packet boundary (peer-reflexive and TURN-relayed addresses); refused candidate lines removed from the remote SDP; the `(rtc_sdp, page_sdp)` pair with rollback and candidate splicing per media section; capture wakes the call thread itself; the PulseAudio lock rule; a hard drift limit, no crossfade; `libopus` failure shown in the capabilities, not in `getUserMedia`; step 10 only if the step 2 trace needs it; the arjun-e16 echo source fact updated.
- 2026-12-23 (live Teams test call): Teams always builds a Web Audio graph for the microphone (`createMediaStreamSource` → `createMediaStreamDestination`, 16 kHz and 48 kHz contexts) and sends the track of the destination. Without `AudioContext` the call ends with code 410/3111. The shim now has a Web Audio subset that records the graph and plays no sound. The call thread still sends the microphone. `AudioWorklet.addModule` rejects; Teams then skips its `wasmvqe` effect. The worklet, real analyser data and `getStats` follow.

## WAV microphone and default availability (OFS-122)

On main 7587957ac, the three API probes are undefined without the flag. With the flag, the local probe gets a live track and accepts the aiortc answer. ICE stays connecting with a loopback-only peer. The call thread uses PulseAudio for capture, the address filter rejects loopback, and the JavaScript stats report is empty. An unset permission currently grants capture.

One option is a process flag with a device path or a virtual PulseAudio source. This would require changing the host environment or preparing an audio server. Another option is to read the file in the driver and carry its samples through the existing document emulation state. Use the second option. It isolates sessions and origins and starts no device for a WAV call. The call thread paces the file with its existing poll deadline. Bare accepts mono and stereo 16-bit PCM at 8–192 kHz, up to 32 MiB. It mixes stereo to mono and interpolates at 48 kHz. The file wraps from its last frame to its first. The page gets a track and never gets a path.

Require an explicit stored grant for a real device. A WAV grants only the emulated input for the selected secure origin and respects a stored denial. A loopback origin with that grant gets one loopback candidate and can use only loopback peers. Ordinary origins keep the address filter. A non-loopback origin with a stored or WAV media grant can see the route interface address. Without media permission, Bare gathers no host candidate and opens no ICE socket. Keep the interface shim lazy and keep `BARE_WEBRTC=0` as the off switch.

Check no-decision, saved grant, denial, origin and session isolation, invalid files, resampling and file wrap. Check decoded inbound audio through `getStats()`. Run three aiortc calls with two tones and a round trip on the data channel. Check Pipecat and public samples. Compare normal pages and the applicable cost rows with main.

Pass `microphone` as a WAV path in the MCP `open` arguments. In a steps file, use `open http://127.0.0.1:7860/client microphone="/path/to/input.wav"`. A new open without the option starts without the WAV. Navigation keeps the WAV grant for the original origin. The grant does not enter the profile.
