//! `shot` on a page that never rests and has a web font. The first layout asks for the font at the end of the step. The shot must
//! wait for the font and not fail.

mod common;

fn route(_: &str, target: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    match target {
        "/f.woff2" => {
            std::thread::sleep(std::time::Duration::from_millis(400));
            (200, "font/woff2", include_bytes!("../../bare/testdata/fonts/noto-sans-ab.woff2").to_vec())
        }
        _ => (200, "text/html", b"<!DOCTYPE html><style>@font-face{font-family:F;src:url(/f.woff2)}p{font-family:F}</style><p>ab</p><script>function f(){requestAnimationFrame(f)}requestAnimationFrame(f)</script>".to_vec()),
    }
}

#[test]
fn a_shot_waits_for_a_font_past_the_limit_of_the_step() {
    let dir = std::env::temp_dir().join(format!("bare-drive-shot-font-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("steps");
    std::fs::write(&file, format!("open {}/\ntimeout 300\nshot x\n", common::serve_route(route))).unwrap();
    let out = dir.join("out");
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_bare-drive"))
        .args(["--quiet", "--size", "300x120", "--out", out.to_str().unwrap()])
        .arg(&file)
        .output()
        .unwrap();
    let json = String::from_utf8_lossy(&run.stdout);
    assert_eq!(run.status.code(), Some(0), "{json}");
    assert!(out.join("x.png").exists(), "{json}");
    std::fs::remove_dir_all(dir).unwrap();
}
