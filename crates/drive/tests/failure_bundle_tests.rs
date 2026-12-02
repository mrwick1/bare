mod common;

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

static HITS: AtomicUsize = AtomicUsize::new(0);
static NEXT: AtomicUsize = AtomicUsize::new(0);

fn temp() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bare-bundle-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    dir
}

fn drive(steps: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_bare-drive"));
    cmd.args(["--quiet", "--timeout", "1000"])
        .arg(steps)
        .env("BARE_DATA_DIR", "")
        .env_remove("BARE_NET_FILL")
        .env_remove("BARE_NET_RECORD")
        .env_remove("BARE_NET_REPLAY");
    cmd
}

#[test]
fn bundle_keeps_only_allowlisted_observation_and_log_metadata() {
    let base = common::serve_route(|_, _, _, _| {
        (200, "text/html", b"<p id=private>fixture_body_secret</p><script>console.warn('fixture_console_secret')</script>".to_vec())
    });
    let dir = temp();
    let steps = dir.join("test.steps");
    let secrets = dir.join("secrets");
    let bundle = dir.join("bundle");
    let raw = dir.join("raw-recording");
    std::fs::write(&steps, format!("open {base}/private?key=fixture_query_secret\nexpect css=#private visible\nexpect title=\"${{TOKEN}}\"\n")).unwrap();
    std::fs::write(&secrets, "TOKEN=fixture_step_secret\n").unwrap();
    let out = drive(&steps)
        .arg("--secrets")
        .arg(secrets)
        .arg("--failure-bundle")
        .arg(&bundle)
        .env("BARE_NET_RECORD", &raw)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let manifest = bundle.join("manifest.json");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["failure"]["line"], 3);
    assert_eq!(value["last_observation"]["http_status"], 200);
    assert!(
        value["logs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["level"] == "warn")
    );
    assert_eq!(value["replay"], "omitted");
    assert!(!text.contains("fixture_"));
    assert!(!text.contains(&base));
    assert_eq!(std::fs::read_dir(&bundle).unwrap().count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&bundle).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(&manifest).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_exportable_failure_replays_with_zero_server_hits() {
    let base = common::serve_route(|_, _, _, _| {
        HITS.fetch_add(1, Ordering::SeqCst);
        (200, "text/html", b"<p id=fixture>synthetic</p>".to_vec())
    });
    let dir = temp();
    let steps = dir.join("test.steps");
    let bundle = dir.join("bundle");
    std::fs::write(
        &steps,
        format!("open {base}/\nexpect css=#fixture visible\nexpect title=wrong\n"),
    )
    .unwrap();
    let out = drive(&steps)
        .arg("--failure-bundle")
        .arg(&bundle)
        .arg("--export-fixture-tape")
        .env("BARE_NET_RECORD", dir.join("record"))
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(bundle.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["replay"], "exported");
    let before = HITS.load(Ordering::SeqCst);
    assert!(before > 0);
    let out = drive(&steps)
        .env("BARE_NET_REPLAY", bundle.join("replay"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["failure"]["line"], 3);
    assert_eq!(HITS.load(Ordering::SeqCst), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_suite_worker_keeps_events_and_failure_manifests_per_test() {
    use std::io::Write;
    use std::process::Stdio;

    let base = common::serve_route(|_, target, _, _| {
        if target == "/saved" {
            (201, "text/plain", b"saved".to_vec())
        } else {
            (
                200,
                "text/html",
                b"<button id=save onclick=\"fetch('/saved', {method:'POST'})\">Save</button>"
                    .to_vec(),
            )
        }
    });
    let dir = temp();
    let suite = dir.join("suite");
    let bundles = dir.join("bundles");
    std::fs::create_dir(&suite).unwrap();
    std::fs::create_dir(&bundles).unwrap();
    let check = "expect request url~/saved method=POST status=201 since=test";
    std::fs::write(
        suite.join("first.steps"),
        format!("open {base}/\nclick css=#save\n{check}\n"),
    )
    .unwrap();
    std::fs::write(
        suite.join("second.steps"),
        format!("open {base}/\n{check}\n"),
    )
    .unwrap();
    let mut worker = Command::new(env!("CARGO_BIN_EXE_bare-drive"))
        .arg("--suite-worker")
        .arg(suite)
        .arg("--failure-bundle")
        .arg(&bundles)
        .args(["--timeout", "500"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    worker
        .stdin
        .take()
        .unwrap()
        .write_all(b"first\nsecond\n")
        .unwrap();
    let out = worker.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let reports: Vec<serde_json::Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0]["ok"], true);
    assert_eq!(reports[1]["ok"], false);
    assert_eq!(reports[1]["failure"]["kind"], "expect");
    assert!(bundles.join("second/manifest.json").is_file());
    assert!(!bundles.join("first").exists());
    std::fs::remove_dir_all(dir).unwrap();
}
