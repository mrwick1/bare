# Web Audio subset for Teams calls (2026-12-23)

## Problem

The Teams test call ended at once with "Sorry, we couldn't connect you" (code 410, sub code 3111). Teams builds a Web Audio graph for the microphone: `new AudioContext({sampleRate})`, `createMediaStreamSource`, then `createMediaStreamDestination`. It sends the track of the destination. Bare had no `AudioContext`, so the call setup threw.

## Change

With `BARE_WEBRTC=1`, `shims/webrtc.js` adds a Web Audio subset:

- `BaseAudioContext` and `AudioContext`: `sampleRate`, `state`, `currentTime` (in 128-frame steps), `resume`, `suspend`, `close`, `setSinkId`, `statechange`.
- Nodes: `GainNode`, `AnalyserNode`, `AudioBufferSourceNode`, `MediaStreamAudioSourceNode`, `MediaStreamAudioDestinationNode`, `AudioDestinationNode`. `connect` and `disconnect` check the context and the indexes, and record the links.
- `AudioParam`, `AudioBuffer`.
- `AudioWorklet.addModule` rejects with `NotSupportedError`. `new AudioWorkletNode` throws `InvalidStateError`, as for a name that is not registered.

The graph plays no sound. The track of a `MediaStreamAudioDestinationNode` is a local audio track; the call thread sends the microphone, as before. An `AnalyserNode` reads silence. `decodeAudioData` rejects.

## Tests

- `crates/bare/src/browser_webaudio_tests.rs`: a microphone graph gives a live audio track, the analyser and buffer members, an unknown worklet processor, and the polyfill line of Teams. The first 3 failed before the change.
- Live, Teams on arjun-e16: the test call connects. Offer and answer, ICE and DTLS connect, the data channel opens, and the call ends by itself after about 20 s. The result page shows "Speaker: Connected" and "Network: Connected". It shows "Microphone: Muted".

## Not done

- `AudioWorklet` (Teams loads its `wasmvqe` noise and echo effect in it).
- Real analyser data and `getStats`. Hypothesis: the "Muted" microphone result comes from the empty `getStats`.
- No cost rows run. The code runs only with `BARE_WEBRTC=1`.
