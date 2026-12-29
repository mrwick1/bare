//! The files of a module graph: no branch waits for the download of another one, and the modules run in the order of the graph.

use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

/// Open a page with `body`, and wait for `load` and for `n` entries in `log`. `/a.js` is not sent before the server got the request for `/b3.js`, the end
/// of the other branch. Gives `log`, and whether that request came in time.
fn load(body: &str, n: usize) -> (String, bool) {
    let html = format!("<!DOCTYPE html><title>t</title><script>var log = []; onload = () => log.push('load'); onerror = m => {{ log.push(m) }}</script>{body}");
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let (deep, late) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
            let (d, l) = (deep.clone(), late.clone());
            let server = serve(move |path| match path {
                "/" => Reply::new(200, Some("text/html"), html.as_str()),
                "/m.js" => Reply::js("import './a.js'; import './b.js'; log.push('m')"),
                "/a.js" => {
                    let end = Instant::now() + Duration::from_secs(5);
                    while !d.load(SeqCst) && Instant::now() < end {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    l.store(!d.load(SeqCst), SeqCst);
                    Reply::js("import './a2.js'; log.push('a')")
                }
                "/a2.js" => Reply::js("import './b3.js'; log.push('a2')"),
                "/b.js" => Reply::js("import './b2.js'; log.push('b')"),
                "/b2.js" => Reply::js("import './b3.js'; log.push('b2')"),
                "/b3.js" => {
                    d.store(true, SeqCst);
                    Reply::js("import './b2.js'; log.push('b3')")
                }
                "/bad.js" => Reply::js("import './b.js'; import './syntax.js'; import './gone.js'"),
                "/bad2.js" => Reply::js("import './gone.js'; import './syntax.js'; import './b.js'"),
                "/syntax.js" => Reply::js("let let = 1"),
                _ => Reply::new(404, Some("text/plain"), "no"),
            });
            let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (800, 600)).unwrap();
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                let mut js = |src: &str| p.browser().map(|b| b.run_script(src).map(|v| b.it.display(v)).unwrap_or_default()).unwrap_or_default();
                if js(&format!("String(log.includes('load') && log.length >= {n})")) == "true" || Instant::now() > end {
                    return (js("log.join()"), !late.load(SeqCst));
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
fn a_branch_does_not_wait_for_the_download_of_another() {
    assert_eq!(load("<script type=module src=/m.js></script>", 7), ("b2,b3,a2,a,b,m,load".into(), true));
    assert_eq!(load("<script type=module>import '/m.js'; log.push('in')</script>", 8), ("b2,b3,a2,a,b,m,in,load".into(), true));
}

#[test]
fn two_imports_of_one_task_do_not_wait_for_each_other() {
    let (log, early) = load("<script>import('/a.js').then(() => log.push('A')); import('/b.js').then(() => log.push('B'))</script>", 8);
    assert!(early, "{log}");
    assert_eq!(log.replace("load,", "").replace(",load", ""), "b2,b3,a2,a,b,A,B");
}

#[test]
fn the_first_error_of_the_graph_counts() {
    let of = |file: &str| load(&format!("<script type=module>import('/{file}').catch(e => log.push(e.name)).then(() => import('/b.js')).then(() => log.push('ok'))</script>"), 6).0.replace("load,", "").replace(",load", "");
    // The syntax error comes before the missing file, and after it. A good module of the bad graph runs later.
    assert_eq!(of("bad.js"), "SyntaxError,b3,b2,b,ok");
    assert_eq!(of("bad2.js"), "TypeError,b3,b2,b,ok");
}
