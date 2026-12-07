//! Tests of a module that is over the size cap of one resource. A Vite dev server serves a large data file or asset as one module.
//! Chrome has no such cap. The error must name the module that was too big, not only the module that imported it.

use crate::eng_new::Peek;
use crate::browser::*;
use crate::browser_fetch::FetchLimits;
use crate::browser_loader::*;
use crate::resources::test_server::{Reply, serve};
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;
use bare_net::http::Client;

fn run(html: &'static str, big: usize, limits: PageLimits) -> (String, PageResult) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        let srv = serve(move |path| match path {
            "/entry.js" => Reply::js(b"import { big } from '/dep.js'; export const v = big;".to_vec()),
            "/dep.js" => {
                let head = b"export const big = 'ok';\n";
                let mut text = vec![b' '; big];
                text[..head.len()].copy_from_slice(head);
                Reply::js(text)
            }
            _ => Reply::new(404, Some("text/plain"), "no"),
        });
        let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
        b.use_virtual_clock();
        let r = b.run_page(PageConfig { url: srv.url("/page.html"), client: Client::new(), limits, fetch: Some((Client::new(), FetchLimits::default())) });
        let v = b.run_script("log").unwrap();
        (b.it.display(v), r)
    }).unwrap().join().unwrap()
}

/// 70 MB: over the old cap of 64 MiB, under the 128 MiB that the HTTP client reads.
#[test]
fn a_module_of_70_mb_loads_and_runs_under_the_default_limits() {
    let html = "<body><script>var log = 'none'</script><script type=module>import { v } from '/entry.js'; log = v;</script>";
    let (log, r) = run(html, 70_000_000, PageLimits::default());
    assert_eq!(log, "ok", "diagnostics: {:?}", r.diagnostics);
    assert_eq!(r.load_errors, 0);
}

#[test]
fn a_dependency_over_the_cap_is_named_in_the_error() {
    let html = "<body><script>var log = 'none'; import('/entry.js').catch(function (e) { log = e.message })</script>\
                <script type=module src='/entry.js'></script>";
    let mut limits = PageLimits::default();
    limits.resources.max_resource_bytes = 100;
    let (log, r) = run(html, 200, limits);
    assert!(log.starts_with("Failed to fetch dynamically imported module: http://"), "{log}");
    assert!(log.contains("/dep.js: the resource is too big"), "{log}");
    assert_eq!(log.matches("/entry.js").count(), 1, "{log}");
    let all = r.diagnostics.join("\n");
    assert!(all.contains("/dep.js: the resource is too big"), "{all}");
}
