//! A steps file configures the test microphone before it loads the page.
mod common;

use std::process::Command;

#[test]
fn an_open_step_selects_a_wave_file() {
    let url = common::serve_route(|_, _, _, _| (200, "text/html", br#"<!doctype html><p>Voice</p><script>
        navigator.mediaDevices.getUserMedia({audio:true}).then(s => window.audio = s.getAudioTracks()[0].readyState, e => window.audio = e.name);
        </script>"#.to_vec()));
    let tmp = std::env::temp_dir();
    let wav = tmp.join(format!("bare drive microphone {}.wav", std::process::id()));
    let steps = tmp.join(format!("bare drive microphone {}.steps", std::process::id()));
    std::fs::write(&wav, b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\xbb\0\0\0\x77\x01\0\x02\0\x10\0data\x02\0\0\0\xff\x01").unwrap();
    std::fs::write(&steps, format!(
        "open {url} microphone={:?}\nexpect js \"window.audio === 'live'\"\nopen {url}\nexpect js \"window.audio === 'NotAllowedError'\"\n",
        wav.to_str().unwrap()
    )).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_bare-drive")).args(["--quiet", "--profile-mode", "memory"]).arg(&steps)
        .env_remove("BARE_WEBRTC").output().unwrap();
    std::fs::remove_file(wav).unwrap();
    std::fs::remove_file(steps).unwrap();
    assert!(result.status.success(), "{}\n{}", String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
}
