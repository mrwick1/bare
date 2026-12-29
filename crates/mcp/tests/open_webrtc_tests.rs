//! A session can select its microphone before the first page script runs.
#![cfg(unix)]

#[path = "../../drive/tests/common/mod.rs"]
mod common;
mod host_common;

use host_common::{Client, Env};
use serde_json::json;

const AUDIO: &str = "navigator.mediaDevices.getUserMedia({audio:true}).then(s => s.getAudioTracks()[0].readyState, e => e.name)";
const PERMISSIONS: &str = "Promise.all(['microphone','camera'].map(name => navigator.permissions.query({name}).then(s => s.state))).then(a => a.join(','))";

fn page() -> String {
    common::serve_route(|_, _, _, _| (200, "text/html", b"<!doctype html><p>Voice</p><script>window.startup = [typeof RTCPeerConnection,typeof navigator.mediaDevices,typeof AudioContext,typeof MediaStream].join(',')</script>".to_vec()))
}

fn client(dir: &Env) -> Client {
    let mut cmd = dir.command(None);
    cmd.env("BARE_MCP_HOST", "0");
    Client::from(cmd)
}

#[test]
fn default_apis_do_not_grant_capture_or_reveal_local_candidates() {
    let env = Env::new("rtc-default");
    let mut c = client(&env);
    c.open("default", None, &page());
    assert_eq!(c.eval("default", "startup"), "function,object,function,function");
    assert_eq!(c.eval("default", PERMISSIONS), "denied,denied");
    assert_eq!(c.eval("default", AUDIO), "NotAllowedError");
    assert_eq!(c.eval("default", "navigator.mediaDevices.getUserMedia({video:true}).then(() => 'granted', e => e.name)"), "NotAllowedError");
    assert_eq!(c.eval("default", r#"
        return await (async () => {
            const pc = new RTCPeerConnection({iceServers:[{urls:'stun:127.0.0.1:9'}]});
            let candidates = 0;
            pc.onicecandidate = e => { if (e.candidate) candidates++; };
            pc.createDataChannel('test');
            const offer = await pc.createOffer();
            await pc.setLocalDescription(offer);
            const sdp = pc.localDescription.sdp;
            pc.close();
            return candidates === 0 && !sdp.includes('a=candidate:') && !sdp.includes('127.0.0.1');
        })();
    "#), "true");
}

#[test]
fn the_wav_grant_stays_with_the_session_and_origin() {
    let env = Env::new("rtc-wave");
    let mut c = client(&env);
    let url = page();
    let wav = env.root.join("my input.wav");
    std::fs::write(&wav, b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\xbb\0\0\0\x77\x01\0\x02\0\x10\0data\x02\0\0\0\xff\x01").unwrap();
    let state = env.root.join("decisions.json");
    for (decision, audio, permissions) in [("denied", "NotAllowedError", "denied,denied"), ("granted", "live", "granted,denied")] {
        std::fs::write(&state, json!({"permissions":[{"origin":url,"name":"microphone","state":decision}]}).to_string()).unwrap();
        c.call("open", json!({"session":"saved","url":url,"state":"file","file":state,"profile_mode":"memory"}));
        assert_eq!(c.eval("saved", AUDIO), audio);
        assert_eq!(c.eval("saved", PERMISSIONS), permissions);
        if decision == "denied" {
            c.call("open", json!({"session":"denied","url":url,"state":"file","file":state,"microphone":wav,"profile_mode":"memory"}));
            assert_eq!(c.eval("denied", AUDIO), "NotAllowedError");
            assert_eq!(c.eval("denied", PERMISSIONS), "denied,denied");
        }
    }
    c.call("open", json!({"session":"wav","url":url,"microphone":wav,"profile_mode":"memory"}));
    assert_eq!(c.eval("wav", PERMISSIONS), "granted,denied");
    assert_eq!(c.eval("wav", AUDIO), "live");
    c.call("emulate", json!({"session":"wav","reset":true}));
    assert_eq!(c.eval("wav", AUDIO), "live");
    assert_eq!(c.eval("wav", "navigator.mediaDevices.enumerateDevices().then(d => d.map(x => x.label).join(',').includes('my input.wav'))"), "false");
    c.open("plain", None, &url);
    assert_eq!(c.eval("plain", AUDIO), "NotAllowedError");
    c.call("act", json!({"session":"wav","op":"goto","url":page()}));
    assert_eq!(c.eval("wav", AUDIO), "NotAllowedError");
}

#[test]
fn a_bad_wav_fails_before_the_current_page_is_replaced() {
    let env = Env::new("rtc-bad-wave");
    let mut c = client(&env);
    let url = page();
    c.open("default", None, &url);
    let wav = env.root.join("input.wav");
    for want in ["No such file", "WAV"] {
        let (reply, error) = c.try_call("open", json!({"session":"default","url":url,"microphone":wav,"profile_mode":"memory"}));
        assert!(error && reply.contains(want), "{reply}");
        assert_eq!(c.eval("default", "document.body.textContent.includes('Voice')"), "true");
        std::fs::write(&wav, b"not a WAV").unwrap();
    }
}

#[test]
fn a_negotiated_data_channel_reports_its_sctp_transport() {
    let env = Env::new("rtc-sctp");
    let mut c = client(&env);
    c.open("default", None, &page());
    assert_eq!(c.eval("default", r#"
        return await (async () => {
            const a = new RTCPeerConnection(), b = new RTCPeerConnection();
            if (a.sctp !== null || b.sctp !== null) return 'premature SCTP transport';
            a.createDataChannel('chat');
            await a.setLocalDescription(await a.createOffer());
            const offered = a.sctp;
            if (offered?.state !== 'connecting') return 'missing SCTP transport after local offer';
            await b.setRemoteDescription(a.localDescription);
            await b.setLocalDescription(await b.createAnswer());
            await a.setRemoteDescription(b.localDescription);
            if (a.sctp !== offered) return 'SCTP transport was replaced';
            const states = [a.sctp?.state, b.sctp?.state];
            a.close();
            b.close();
            return states.join(',') + ',' + a.sctp?.state;
        })()
    "#), "connecting,connecting,closed");
}
