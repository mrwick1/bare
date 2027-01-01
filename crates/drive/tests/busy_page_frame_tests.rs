//! A page whose animation frames come one after the other (each is slower than the frame rate) still gives its child frames and its
//! `load` event a turn.

mod common;

use std::time::{Duration, Instant};

fn route(_: &str, target: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    let body = match target {
        // The child needs several turns: two scripts, a timer and a message.
        "/kid" => "<!DOCTYPE html><p>kid</p><script src=/a.js></script><script src=/b.js></script>".to_string(),
        "/a.js" => return (200, "text/javascript", b"window.a = 1".to_vec()),
        "/b.js" => return (200, "text/javascript", b"setTimeout(function () { parent.postMessage('kid ' + a, '*') }, 10)".to_vec()),
        _ => "<!DOCTYPE html><title>t</title><p id=o>wait</p><p id=l>no</p><script>function f(){requestAnimationFrame(f);\
              var t=performance.now();while(performance.now()-t<40);}f();onmessage=function(e){document.getElementById('o').textContent=e.data};\
              onload=function(){document.getElementById('l').textContent='loaded'}</script><iframe src=/kid></iframe>".to_string(),
    };
    (200, "text/html", body.into_bytes())
}

#[test]
fn a_busy_animation_does_not_stop_a_child_frame_and_the_load_event() {
    let dir = std::env::temp_dir().join(format!("bare-drive-busy-frame-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("steps");
    std::fs::write(&file, format!("timeout 8000\nopen {}/\nexpect js \"document.getElementById('l').textContent=='loaded'\"\nexpect js \"document.getElementById('o').textContent=='kid 1'\"\n", common::serve_route(route))).unwrap();
    let start = Instant::now();
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_bare-drive")).args(["--quiet", "--out"]).arg(dir.join("out")).arg(&file).output().unwrap();
    let took = start.elapsed();
    let json = String::from_utf8_lossy(&run.stdout).to_string();
    assert_eq!(run.status.code(), Some(0), "{took:?} {json} {}", String::from_utf8_lossy(&run.stderr));
    assert!(took < Duration::from_secs(4), "{took:?}: {json}");
    std::fs::remove_dir_all(dir).unwrap();
}
