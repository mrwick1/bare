mod common;

use bare_drive::{
    run::{Options, Redactor, Session, set_cancel},
    steps::parse,
};
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

static CANCEL_WRITES: AtomicUsize = AtomicUsize::new(0);
static NEXT_DOWNLOAD: AtomicUsize = AtomicUsize::new(0);
static LATE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

fn fixture(method: &str, target: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    match target {
        "/write" => {
            (if method == "POST" { 201 } else { 405 }, "text/plain", b"saved".to_vec())
        }
        "/held" => {
            let ready = LATE.0.lock().unwrap();
            drop(LATE.1.wait_while(ready, |ready| !*ready).unwrap());
            (202, "text/plain", b"late".to_vec())
        }
        "/file" => (200, "text/plain", b"three".to_vec()),
        "/popup" => (200, "text/html", b"<p>Popup</p>".to_vec()),
        "/bad" => (503, "text/html", b"<p>Unavailable</p>".to_vec()),
        _ => (200, "text/html", br#"<!doctype html>
<button id=write onclick="fetch('/write', {method:'POST'})">Write</button>
<button id=cancel-write onclick="window.writes = (window.writes || 0) + 1; fetch('/cancel-write', {method:'POST'})">Write once</button>
<button id=idle>Idle</button>
<button id=held onclick="fetch('/held')">Hold</button>
<button id=popup onclick="window.open('/popup')">Popup</button>
<button id=bad onclick="window.open('/bad')">Bad</button>
<a id=file download="out.txt" href="/file">Download</a>"#.to_vec()),
    }
}

fn session(
    base: &str,
    steps: &str,
    timeout: Duration,
) -> (Session, Options, Redactor, Vec<bare_drive::steps::Step>) {
    let opt = Options {
        size: (800, 600),
        timeout,
        out: None,
        window: false,
        progress: false,
    };
    let list = parse(&format!("open {base}/\n{steps}"), &Default::default()).unwrap();
    let mut session = Session::new(&opt);
    session.track_step_events(&list, &opt);
    (session, opt, Redactor::default(), list)
}

fn run(base: &str, steps: &str) -> bare_drive::run::Report {
    let (mut s, opt, mut red, list) = session(base, steps, Duration::from_secs(2));
    let dir = std::env::temp_dir().join(format!(
        "bare-drive-events-{}-{}",
        std::process::id(),
        NEXT_DOWNLOAD.fetch_add(1, Ordering::Relaxed)
    ));
    s.set_downloads(bare::Downloads::new(dir.clone()));
    for step in &list {
        if !s.step(step, &opt, &mut red) {
            break;
        }
    }
    let report = s.finish();
    let _ = std::fs::remove_dir_all(dir);
    report
}

#[test]
fn http_completion_matches_method_status_and_scope() {
    let base = common::serve_route(fixture);
    let ok = run(
        &base,
        "click css=#write\nexpect request url~/write method=POST status=201\nclick css=#idle\nexpect request url~/write method=POST status=201 since=test",
    );
    assert!(ok.ok, "{:?}", ok.failure);
    for check in [
        "expect request url~/write method=GET status=201",
        "expect request url~/write method=POST status=200",
        "click css=#idle\nexpect request url~/write method=POST status=201",
    ] {
        assert!(
            !run(&base, &format!("click css=#write\n{check}")).ok,
            "{check}"
        );
    }
    assert!(
        !run(
            &base,
            "expect request url~/write method=POST status=201 since=test"
        )
        .ok
    );
}

#[test]
fn a_late_reply_does_not_belong_to_the_next_action() {
    let base = common::serve_route(fixture);
    let (mut s, opt, mut red, list) = session(
        &base,
        "click css=#held\nclick css=#idle\nexpect request url~/held method=GET status=202\nexpect request url~/held method=GET status=202 since=test",
        Duration::from_millis(500),
    );
    for step in &list[..3] {
        assert!(s.step(step, &opt, &mut red));
    }
    *LATE.0.lock().unwrap() = true;
    LATE.1.notify_all();
    assert!(!s.step(&list[3], &opt, &mut red));
    assert!(s.step(&list[4], &opt, &mut red));
}

#[test]
fn cancellation_during_an_event_wait_does_not_resend_input() {
    let base = common::serve_route(|_, target, _, _| {
        if target == "/cancel-write" {
            CANCEL_WRITES.fetch_add(1, Ordering::SeqCst);
            (201, "text/plain", b"saved".to_vec())
        } else {
            fixture("", target, "", None)
        }
    });
    let (mut s, opt, mut red, list) = session(
        &base,
        "click css=#cancel-write\nexpect request url~/never method=POST status=201",
        Duration::from_secs(2),
    );
    assert!(s.step(&list[0], &opt, &mut red));
    let token = Arc::new(AtomicBool::new(false));
    set_cancel(Some(token.clone()));
    assert!(s.step(&list[1], &opt, &mut red));
    // The time counts from the end of the click: on a busy machine the click itself takes longer than this.
    let waiter = std::thread::spawn(move || {
        std::thread::park_timeout(Duration::from_millis(50));
        token.store(true, Ordering::SeqCst);
    });
    assert!(!s.step(&list[2], &opt, &mut red));
    set_cancel(None);
    waiter.join().unwrap();
    assert_eq!(s.rep.failure.as_ref().unwrap().1.kind, "cancelled");
    assert_eq!(s.eval("window.writes".into()).unwrap(), "1");
    let _ = s.finish();
    assert_eq!(CANCEL_WRITES.load(Ordering::SeqCst), 1);
}

#[test]
fn downloads_require_completion_and_exact_file_size() {
    let base = common::serve_route(fixture);
    let (mut s, opt, mut red, list) = session(
        &base,
        "click css=#file\nexpect download bytes=5\nexpect download bytes=5",
        Duration::from_millis(500),
    );
    let dir = std::env::temp_dir().join(format!("bare-drive-download-{}", std::process::id()));
    let dl = bare::Downloads::new(dir.clone());
    s.set_downloads(dl.clone());
    for step in &list[..3] {
        assert!(s.step(step, &opt, &mut red), "{:?}", s.rep.failure);
    }
    let path = &dl.list()[0].path;
    assert_eq!(std::fs::read(path).unwrap(), b"three");
    std::fs::write(path, b"shorter or longer").unwrap();
    assert!(!s.step(&list[3], &opt, &mut red));
    std::fs::remove_dir_all(dir).unwrap();
    assert!(!run(&base, "click css=#file\nexpect download bytes=4").ok);
    assert!(!run(&base, "expect download bytes=5 since=test").ok);
}

#[test]
fn a_tab_request_and_a_ready_tab_are_distinct() {
    let base = common::serve_route(fixture);
    let good = run(
        &base,
        "click css=#popup\nexpect tab requested url~/popup\nexpect tab ready url~/popup",
    );
    assert!(good.ok, "{:?}", good.failure);
    let bad = run(
        &base,
        "click css=#bad\nexpect tab requested url~/bad\nexpect tab ready url~/bad",
    );
    assert_eq!(bad.failure.as_ref().map(|f| f.0), Some(4));
}
