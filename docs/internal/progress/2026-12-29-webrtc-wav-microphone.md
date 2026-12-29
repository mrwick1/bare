# 2026-12-29 WebRTC test microphone

OFS-122. Bare exposes WebRTC by default and loads the shim on first use. Set `BARE_WEBRTC=0` to disable it. Capture and the Permissions API use the same decision. A physical device requires a stored grant. Bare leaves `navigator.mediaDevices` undefined in insecure contexts.

An MCP `open` accepts `"microphone":"/absolute/path/input.wav"`. A steps file accepts `open URL microphone="input.wav"`. Bare reads the PCM before it loads the page. It keeps the grant for the selected origin in that session. A denial takes precedence. The WAV loops at 48 kHz mono and uses no PulseAudio stream. The call thread measures remote PCM for `getStats()`.

The loopback mode applies to a WAV grant for a loopback origin. It uses an IPv4 loopback socket and accepts only IPv4 loopback peers. A page with no media grant receives no host candidate. A public origin with a media grant can see the route interface address. The address filter still refuses loopback for public origins.

## Local calls

Baseline 7587957ac showed all four API probes as undefined without the old flag. The old flag gave a live track and accepted the answer from aiortc 1.18.0. A peer with only a loopback candidate stayed in ICE connecting. Using a LAN candidate connected and opened the data channel. Capture then failed with `pa_context_connect failed`.

On archMachine, two runs through bare-drive and one through bare-mcp connected with aiortc over localhost. The fixture was a looping 22,050 Hz stereo WAV with a 733 Hz tone. The peer received 52,800 decoded samples per run and measured 733.6 Hz before and after the file wrapped. The page received nonzero audio energy for the peer's 1097 Hz tone. All three runs echoed `ping` on the data channel with PulseAudio pointed at a nonexistent socket. The opt-out removed all four APIs in the same local probe.

Pipecat 1.19.0 and its SmallWebRTC prebuilt UI 2.5.0 installed and loaded without a key. The stock UI stopped before signaling because its audio observer requires `AudioWorklet`. The released SmallWebRTC transport accepts an injected media manager. With that public hook and a manager that calls `getUserMedia`, the transport completed the call with Pipecat. The peer measured 733.64 Hz in 52,800 samples. The page reported 90 inbound Opus packets and 0.05525 seconds of full-scale-equivalent audio energy. The peer fixture started reading after the connection reached connected. Starting the read before ICE completed let Pipecat's idle timer disable reception. The `chat` data channel sent the transport's track status messages.

## Public pages

| Page | Result |
| --- | --- |
| [WebRTC audio peer connection](https://webrtc.github.io/samples/src/content/peerconnection/audio/) | Both peers connected with decoded audio and a live remote track. The graph code threw `Cannot read properties of undefined (reading 'match')` in `repaint`. |
| [WebRTC video peer connection](https://webrtc.github.io/samples/src/content/peerconnection/pc1/) | Start requested the physical camera and returned `NotAllowedError`. |
| [WebRTC data channel](https://webrtc.github.io/samples/src/content/datachannel/basic/) | Both peers connected and the receive field showed the text sent from the page. The sample produced no console errors after `sctp` became available on the first data-channel offer. |
| [WebRTC trickle ICE](https://webrtc.github.io/samples/src/content/peerconnection/trickle-ice/) | Gather stopped before creating a peer. The page could not read `servers[i].value` from the server list. |
| [WebRTC getUserMedia audio](https://webrtc.github.io/samples/src/content/getusermedia/audio/) | The sample's audio element got a live track. |
| [WebRTC getUserMedia video](https://webrtc.github.io/samples/src/content/getusermedia/gum/) | The camera request returned `NotAllowedError`. |
| [WebRTC Web Audio input](https://webrtc.github.io/samples/src/content/peerconnection/webaudio-input/) | The sample stopped at the existing `decodeAudioData` stub with `EncodingError`. |
| [Mozilla video and audio loopback](https://mozilla.github.io/webrtc-landing/pc_test.html) | The audio-only option got past device permission. It stopped at the legacy `addStream` method. |
| [BrowserLeaks WebRTC](https://browserleaks.com/webrtc) | The page loaded. A probe with the WAV got a live track. With no grant, the page reported denied, and a data-channel offer had no ICE candidates. |
| [OnlineMicTest](https://www.onlinemictest.com/) | The landing page loaded with a WAV grant and an API probe got a live track. The site's mic test did not run. |

Unauthenticated comparisons covered YouTube, Reddit, GitHub, Figma, Notion, Amazon, Airbnb, AWS Documentation, Hacker News and Wikipedia. YouTube had an empty text body on both builds. Amazon had a blank result and a synchronous XHR error on one run. A retry on the new build loaded text with clean consoles with the default and with the opt-out. The other eight pages showed text and no new console errors. CPU during the first two seconds after open varied on pages that were still doing work. That sample could not establish idle CPU on those sites.

## Legacy calls and the canvas font

`RTCPeerConnection` now has the legacy `addStream` method and `addstream` event. A 2D canvas context now starts with the font `10px sans-serif`. A second run with the WAV microphone on archMachine gave these results, with no console errors:

- The WebRTC audio sample connected. The receiver got 400 packets with audio energy, and the graph code no longer throws.
- The Mozilla loopback page connected in audio-only mode. Each peer got about 400 packets with audio energy.
- The data-channel sample still received its text. The microphone sample still got a live track with the WAV and `NotAllowedError` without it.

The two tests are in `browser_webrtc_stream_tests.rs`. The cost rows below are from before this change.

## Cost

On archMachine, optimized bare-drive opened a plain data URL and checked text in three clean processes per variant. Median open was 0.5 ms on main 7587957ac and 0.3 ms on the feature branch. The full ranges were 0.4–152.1 ms and 0.3–0.3 ms. Peak RSS was 20,492–20,584 KiB before, 20,932–21,204 KiB after, and 21,240–21,440 KiB with the new build's opt-out. A plain page in bare-mcp ran without a call thread.

The 16 `browser_load` rows used three instruction counts per row and allocator. Mean change was +0.027% with glibc and +0.025% with jemalloc. The largest increase was +0.180%. No row exceeded +0.5%.

## Checks

All 11 targeted tests passed. They cover default denial, saved microphone permission, WAV scope, invalid paths and formats, resampling, looping, loopback filtering, the drive steps entry point, SCTP and the existing RTC loopback. The all-target checks passed for bare, bare-rtc, bare-drive and bare-mcp.

## Untested

Live Teams, physical microphone and camera capture, TURN, IPv6-only calls, a stock Pipecat call past the AudioWorklet gate and the full test suite.
