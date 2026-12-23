//! Tests of the Web Audio subset (`shims/webrtc.js`): the graph that Teams builds for a call.

use crate::browser_fetch_tests::{reply, serve};
use crate::browser_xhr_tests::{browser, js, settle_for};
use std::time::Duration;

fn run(src: &str) -> String {
    crate::browser_webrtc::TEST.store(true, std::sync::atomic::Ordering::Relaxed);
    let srv = serve(|_| reply(404, &[], b""));
    let mut b = browser(srv.port);
    b.set_document_url(&format!("http://127.0.0.1:{}/page.html", srv.port)).unwrap();
    let r = js(&mut b, &format!("var out = []; function fail(e) {{ out.push('fail ' + e); }} {src}"));
    assert!(!["throw", "other", "unsupp", "limit"].iter().any(|p| r.starts_with(p)), "{r}");
    settle_for(&mut b, Duration::from_millis(300));
    js(&mut b, "out.join('|')")
}

#[test]
fn a_microphone_graph_gives_a_live_audio_track() {
    let got = run("
        var ac = new AudioContext({ latencyHint: 'interactive', sampleRate: 16000 });
        out.push(ac.sampleRate, ac.state, ac instanceof BaseAudioContext, ac.destination instanceof AudioNode);
        navigator.mediaDevices.getUserMedia({ audio: true }).then(function (s) {
            var src = ac.createMediaStreamSource(s), g = ac.createGain(), dst = ac.createMediaStreamDestination();
            out.push(src.connect(g) === g, g.gain.value, g.connect(dst) === dst);
            var t = dst.stream.getAudioTracks()[0];
            out.push(dst.stream instanceof MediaStream, t.kind, t.readyState);
            return ac.close();
        }).then(function () { out.push(ac.state); }).catch(fail);
    ");
    assert_eq!(got, "16000|running|true|true|true|1|true|true|audio|live|closed");
}

#[test]
fn an_analyser_and_a_buffer_work() {
    let got = run("
        var ac = new AudioContext(), a = ac.createAnalyser();
        a.fftSize = 2048;
        var f = new Float32Array(a.fftSize); f[0] = 1; a.getFloatTimeDomainData(f);
        var b = ac.createBuffer(2, 480, 48000);
        b.getChannelData(1)[3] = 0.5;
        var n = ac.createBufferSource(); n.buffer = b;
        out.push(a.frequencyBinCount, f[0], b.duration, b.numberOfChannels, b.getChannelData(1)[3], n.buffer === b, typeof n.start, ac.sampleRate);
    ");
    assert_eq!(got, "1024|0|0.01|2|0.5|true|function|48000");
}

#[test]
fn an_unknown_worklet_processor_throws() {
    let got = run("
        var ac = new AudioContext();
        try { new AudioWorkletNode(ac, 'nope'); out.push('made'); } catch (e) { out.push(e.name); }
        out.push(typeof ac.audioWorklet.addModule);
    ");
    assert_eq!(got, "InvalidStateError|function");
}

#[test]
fn a_polyfill_line_keeps_the_class() {
    let got = run("
        var e = document.createElement('div'); e.id = 'app'; document.body.appendChild(e); window.app;
        window.MediaStream = window.MediaStream || window.webkitMediaStream;
        window.AudioContext = window.AudioContext || window.webkitAudioContext;
        out.push(typeof AudioContext, new AudioContext().state, typeof window.GainNode, typeof window.MediaStreamAudioSourceNode);
    ");
    assert_eq!(got, "function|running|function|function");
}
