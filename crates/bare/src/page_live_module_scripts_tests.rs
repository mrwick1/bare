//! The module scripts of a document: their graphs download together, they run in order, and no one waits for the files of a later one.

use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Open a page with `body`, and wait for `load` and for `n` entries in `log`. A file of `files` is `(path, script, path that must be asked for before
/// the reply)`. Gives `log`, the requests, and the files that waited 5 s for nothing.
fn load(body: &str, n: usize, files: &'static [(&str, &str, &str)]) -> (String, Vec<String>, Vec<String>) {
    let html = format!("<!DOCTYPE html><title>t</title><script>var log = []; onload = () => log.push('load'); onerror = m => {{ log.push(m) }}</script>{body}");
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let seen = Arc::new((Mutex::new((Vec::<String>::new(), Vec::<String>::new())), Condvar::new()));
            let s = seen.clone();
            let server = serve(move |path| {
                let mut g = s.0.lock().unwrap();
                g.0.push(path.to_string());
                s.1.notify_all();
                if path == "/" {
                    return Reply::new(200, Some("text/html"), html.as_str());
                }
                let Some((_, text, first)) = files.iter().find(|f| f.0 == path) else { return Reply::new(404, Some("text/plain"), "no") };
                if !first.is_empty() {
                    let (mut g, t) = s.1.wait_timeout_while(g, Duration::from_secs(5), |g| !g.0.iter().any(|p| p == first)).unwrap();
                    if t.timed_out() {
                        g.1.push(path.to_string());
                    }
                }
                Reply::js(*text)
            });
            let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (800, 600)).unwrap();
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                let mut js = |src: &str| p.browser().map(|b| b.run_script(src).map(|v| b.it.display(v)).unwrap_or_default()).unwrap_or_default();
                if js(&format!("String(log.includes('load') && log.length >= {n})")) == "true" || Instant::now() > end {
                    let mut g = seen.0.lock().unwrap();
                    let mut asked = std::mem::take(&mut g.0);
                    asked.retain(|p| p.ends_with(".js"));
                    asked.sort();
                    return (js("log.join()"), asked, std::mem::take(&mut g.1));
                }
                let (_, next) = p.tick();
                p.nap(next, Duration::from_millis(5), Duration::from_millis(20));
            }
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn the_graphs_of_the_scripts_download_together() {
    // The first script waits for `/a.js`, and that waits for the end of each other graph.
    let (log, asked, late) = load(
        "<script type=module src=/1.js></script><script type=module>import '/c.js'; log.push('in')</script><script type=module src=/3.js></script>",
        8,
        &[
            ("/1.js", "import './a.js'; log.push(1)", ""),
            ("/a.js", "import './a2.js'; log.push('a')", "/c2.js"),
            ("/a2.js", "log.push('a2')", "/d2.js"),
            ("/c.js", "import './c2.js'; log.push('c')", ""),
            ("/c2.js", "", ""),
            ("/3.js", "import './d.js'; import './c.js'; log.push(3)", ""),
            ("/d.js", "import './d2.js'; log.push('d')", ""),
            ("/d2.js", "", ""),
        ],
    );
    assert_eq!((log.as_str(), late.len()), ("a2,a,1,c,in,d,3,load", 0), "{late:?}");
    assert_eq!(asked, ["/1.js", "/3.js", "/a.js", "/a2.js", "/c.js", "/c2.js", "/d.js", "/d2.js"], "each file once");
}

#[test]
fn a_script_does_not_wait_for_the_files_of_a_later_one() {
    let (log, _, late) = load(
        "<script type=module src=/1.js></script><script type=module src=/2.js></script>",
        5,
        &[
            ("/1.js", "import './a.js'; log.push(1); fetch('/ran')", ""),
            ("/a.js", "log.push('a')", "/s.js"),
            ("/2.js", "import './s.js'; log.push(2)", ""),
            ("/s.js", "import './a.js'; log.push('s')", "/ran"),
        ],
    );
    assert_eq!((log.as_str(), late.len()), ("a,1,s,2,load", 0), "{late:?}");
}

#[test]
fn a_script_that_another_one_imports_downloads_once() {
    let (log, asked, _) = load(
        "<script type=module src=/1.js></script><script type=module src=/2.js></script><script type=module src=/2.js></script>",
        4,
        &[("/1.js", "import './2.js'; log.push(1)", ""), ("/2.js", "import './a.js'; log.push(2)", ""), ("/a.js", "log.push('a')", "")],
    );
    assert_eq!((log.as_str(), asked.len()), ("a,2,1,load", 3), "{asked:?}");
}

#[test]
fn a_bad_script_stops_no_other() {
    let (log, asked, _) = load(
        "<script type=module src=/1.js></script><script type=module src=/syntax.js></script><script type=module>let let = 1</script>\
         <script type=module src=/gone.js onerror=\"log.push('gone')\"></script><script type=module src=/deep.js onerror=\"log.push('deep')\"></script>\
         <script type=module src=/last.js></script>",
        7,
        &[
            ("/1.js", "import './a.js'; log.push(1)", ""),
            ("/a.js", "log.push('a')", "/last.js"),
            ("/syntax.js", "let let = 1", ""),
            ("/deep.js", "import './gone.js'; import './a.js'", ""),
            ("/last.js", "import './a.js'; log.push('last')", ""),
        ],
    );
    let log: Vec<&str> = log.split(',').map(|s| if s.contains("SyntaxError") { "SyntaxError" } else { s }).collect();
    assert_eq!(log, ["a", "1", "SyntaxError", "SyntaxError", "gone", "deep", "last", "load"]);
    assert_eq!(asked, ["/1.js", "/a.js", "/deep.js", "/gone.js", "/last.js", "/syntax.js"], "each file once");
}
