//! The history of visits (`visit_log.rs`): the log in the profile, its index in memory, the search.

use crate::visit_log::History;
use crate::profile::Profile;
use std::path::PathBuf;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bare-history-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

const DAY: u64 = 86_400;

fn urls(h: &History, text: &str) -> Vec<String> {
    h.search(text, 8).into_iter().map(|e| e.url.clone()).collect()
}

#[test]
fn a_visit_is_found_by_its_url_or_its_title() {
    let mut h = History::in_memory();
    h.visit("https://rust-lang.org/", "Rust Programming Language", 100);
    h.visit("https://example.com/", "Example Domain", 100);
    assert_eq!(urls(&h, "rust"), vec!["https://rust-lang.org/"]);
    assert_eq!(urls(&h, "DOMAIN"), vec!["https://example.com/"]);
    // Each word must match, in any order.
    assert_eq!(urls(&h, "language rust"), vec!["https://rust-lang.org/"]);
    assert!(urls(&h, "rust domain").is_empty());
    assert!(urls(&h, "").is_empty());
}

#[test]
fn more_visits_and_newer_visits_rank_first() {
    let mut h = History::in_memory();
    let now = 100 * DAY;
    h.visit("https://a.test/old", "page", now - 60 * DAY);
    h.visit("https://a.test/new", "page", now);
    for _ in 0..5 {
        h.visit("https://a.test/often", "page", now - DAY);
    }
    assert_eq!(urls(&h, "page"), vec!["https://a.test/often", "https://a.test/new", "https://a.test/old"]);
}

#[test]
fn only_web_pages_are_kept() {
    let mut h = History::in_memory();
    h.visit("about:blank", "", 1);
    h.visit("data:text/html,x", "", 1);
    h.visit("file:///etc/passwd", "", 1);
    assert_eq!(h.len(), 0);
}

#[test]
fn a_title_that_comes_later_replaces_the_url_as_the_name() {
    let mut h = History::in_memory();
    h.visit("https://a.test/", "", 1);
    h.retitle("https://a.test/", "Alpha");
    assert_eq!(urls(&h, "alpha"), vec!["https://a.test/"]);
    assert_eq!(h.search("alpha", 1)[0].visits, 1);
}

#[test]
fn the_log_keeps_the_visits_across_runs() {
    let d = dir("runs");
    let p = Profile::open(&d).unwrap();
    {
        let mut h = History::open(&p);
        h.visit("https://a.test/", "", 1);
        h.retitle("https://a.test/", "Alpha");
        h.visit("https://a.test/", "Alpha", 2);
        h.visit("https://b.test/", "Beta", 3);
    }
    let h = History::open(&p);
    assert_eq!(h.len(), 2);
    let a = &h.search("alpha", 1)[0];
    assert_eq!((a.visits, a.last, a.title.as_str()), (2, 2, "Alpha"));
}

#[test]
fn a_torn_last_record_is_dropped_and_the_log_goes_on() {
    let d = dir("torn");
    let p = Profile::open(&d).unwrap();
    History::open(&p).visit("https://a.test/", "Alpha", 1);
    // A crash in the middle of a write leaves part of a record.
    let f = d.join("history.log");
    let mut b = std::fs::read(&f).unwrap();
    b.extend_from_slice(&[9, 0, 0]);
    std::fs::write(&f, b).unwrap();
    History::open(&p).visit("https://b.test/", "Beta", 2);
    let h = History::open(&p);
    assert_eq!(h.len(), 2);
    assert_eq!(urls(&h, "beta"), vec!["https://b.test/"]);
}

#[test]
fn a_log_with_many_repeats_is_written_again_compact() {
    let d = dir("compact");
    let p = Profile::open(&d).unwrap();
    {
        let mut h = History::open(&p);
        for t in 0..500 {
            h.visit("https://a.test/", "Alpha", t);
        }
    }
    let before = std::fs::metadata(d.join("history.log")).unwrap().len();
    let h = History::open(&p);
    let after = std::fs::metadata(d.join("history.log")).unwrap().len();
    assert!(after * 10 < before, "{before} -> {after}");
    assert_eq!(h.search("alpha", 1)[0].visits, 500);
}

mod shell {
    use crate::browser_session::SessionConfig;
    use crate::page::Page;
    use crate::resources::test_server::{Reply, serve};
    use crate::shell::Shell;
    use bare_net::http::Client;
    use bare_window::{App, Control};
    use std::time::{Duration, Instant};

    const LIMIT: Duration = Duration::from_secs(10);

    #[test]
    fn each_document_of_a_tab_is_a_visit_with_its_title() {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                let server = serve(|path| match path {
                    "/two" => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>Second page</title>"),
                    _ => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>First page</title><script>setTimeout(() => document.title = 'Renamed', 20)</script>"),
                });
                let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (800, 600)).unwrap();
                p.wait_load(LIMIT).unwrap();
                let mut s = Shell::new(p, &server.url("/"), Client::new(), (800, 600));
                s.tick(&mut Control::default());
                s.open(&server.url("/two"), true).unwrap();
                let end = Instant::now() + LIMIT;
                while s.history().search("renamed", 1).is_empty() || s.history().search("second", 1).is_empty() {
                    assert!(Instant::now() < end, "the visits are not in the history");
                    s.tick(&mut Control::default());
                    std::thread::sleep(Duration::from_millis(5));
                }
                assert_eq!(s.history().len(), 2);
                assert_eq!(s.history().search("renamed", 1)[0].url, server.url("/"));
                assert_eq!(s.history().search("renamed", 1)[0].visits, 1);
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
