//! A module is downloaded once: a script of the document, and a module that a `<link rel=modulepreload>` names before it is imported.

use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};
use std::time::{Duration, Instant};

/// Open a page with `body` and wait for `load`. Gives `log`, and the requests for `/m.js`, `/dep.js` and `/c.js`.
fn load(body: &str) -> (String, [usize; 3]) {
    load_until(body, "log.includes('load')")
}

/// `load`, and wait for `until`.
fn load_until(body: &str, until: &str) -> (String, [usize; 3]) {
    let until = format!("String(!!({until}))");
    let html = format!("<!DOCTYPE html><title>t</title><script>var log = []; onload = () => log.push('load')</script>{body}");
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let server = serve(move |path| match path {
                "/" => Reply::new(200, Some("text/html"), html.as_str()),
                "/m.js" => Reply::js("import { d } from './dep.js'; log.push('m' + d)"),
                "/dep.js" => Reply::js("export const d = 1"),
                "/c.js" => Reply::js("log.push('c')"),
                _ => Reply::new(404, Some("text/plain"), "no"),
            });
            let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (800, 600)).unwrap();
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                let mut js = |src: &str| p.browser().map(|b| b.run_script(src).map(|v| b.it.display(v)).unwrap_or_default()).unwrap_or_default();
                if js(&until) == "true" || Instant::now() > end {
                    return (js("String(log)"), ["/m.js", "/dep.js", "/c.js"].map(|p| server.hits(p)));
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
fn a_module_script_is_downloaded_once() {
    assert_eq!(load("<script type=module src=/m.js></script>"), ("m1,load".into(), [1, 1, 0]));
    assert_eq!(load("<script type=module async src=/m.js></script>"), ("m1,load".into(), [1, 1, 0]));
}

#[test]
fn a_module_script_in_two_elements_is_downloaded_once_and_runs_once() {
    assert_eq!(load("<script type=module src=/m.js></script><script type=module src=/m.js></script>"), ("m1,load".into(), [1, 1, 0]));
}

#[test]
fn a_module_script_keeps_its_place() {
    assert_eq!(load("<script type=module src=/m.js></script><script defer src=/c.js></script>"), ("m1,c,load".into(), [1, 1, 1]));
    assert_eq!(load("<script type=module src=/m.js></script><script src=/c.js></script>"), ("c,m1,load".into(), [1, 1, 1]));
}

#[test]
fn a_file_that_is_a_script_and_a_module_runs_as_both() {
    // Two requests, as in Chrome with no HTTP cache for the file: a module request is a CORS request.
    let (log, n) = load("<script type=module src=/c.js></script><script src=/c.js></script>");
    assert_eq!((log.as_str(), n), ("c,c,load", [0, 0, 2]));
}

#[test]
fn a_module_that_a_link_names_is_downloaded_once() {
    let link = "<link rel=modulepreload href=/dep.js>";
    assert_eq!(load(&format!("{link}<script type=module src=/m.js></script>")), ("m1,load".into(), [1, 1, 0]));
    // The page names the script itself too, as Vite does.
    assert_eq!(load(&format!("<link rel=modulepreload href=/m.js>{link}<script type=module src=/m.js></script>")), ("m1,load".into(), [1, 1, 0]));
    // A module that an `import()` asks for later, and one that nothing asks for.
    let later = "<script type=module>import('/m.js').then(() => log.push('in'))</script>";
    let (log, n) = load(&format!("{link}<link rel=modulepreload href=/m.js><link rel=modulepreload href=/c.js>{later}"));
    assert!(log.contains("m1"), "{log}");
    assert_eq!(n, [1, 1, 1]);
}

#[test]
fn a_module_that_a_script_links_and_imports_is_downloaded_once() {
    // Vite adds a link for each file of the graph, and calls `import()` in the same task. Each link gets one `load`.
    let vite = "<script>for (const h of ['/m.js', '/dep.js', '/c.js']) { const l = document.createElement('link'); l.rel = 'modulepreload'; l.href = h; l.onload = () => log.push('l'); document.head.append(l) }
        import('/m.js').then(() => log.push('in'))</script>";
    let (log, n) = load_until(vite, "log.filter(x => x == 'l').length == 3 && log.includes('in') && log.includes('load')");
    assert_eq!((log.matches("m1").count(), log.matches('l').count(), n), (1, 4, [1, 1, 1]), "{log}");
}

#[test]
fn a_link_for_a_module_that_ran_downloads_nothing() {
    let body = "<script type=module src=/m.js></script><script type=module>const l = document.createElement('link'); l.rel = 'modulepreload'; l.href = '/dep.js'; l.onload = () => log.push('link'); document.head.append(l)</script>";
    let (log, n) = load_until(body, "log.includes('link') && log.includes('load')");
    assert_eq!((log.matches("link").count(), n), (1, [1, 1, 0]), "{log}");
}

#[test]
fn a_page_sees_that_modulepreload_links_work() {
    // The fallback of Vite downloads each link with `fetch` when the browser does not know them.
    let vite = "<link rel=modulepreload href=/m.js><script type=module>const l = document.createElement('link').relList;
        if (!l.supports('modulepreload')) for (const e of document.querySelectorAll('link')) fetch(e.href); log.push([l.supports('ModulePreload'), document.createElement('a').relList.supports('modulepreload')])</script><script type=module src=/m.js></script>";
    assert_eq!(load(vite), ("true,false,m1,load".into(), [1, 1, 0]));
}
