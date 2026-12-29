//! Tests of iframes whose document is their `srcdoc` attribute (`browser_child.rs`): the document, its origin and the `sandbox` rules.
//! The pages load over loopback HTTP from a throwaway server of this process.

use crate::browser_loader::*;
use crate::browser_session::*;
use crate::resources::test_server::{Reply, Server, serve};
use crate::js_limits::EvalLimits;
use std::time::Duration;

/// Load `page` at `/` and run it until it settles. Gives the text that the page put in `localStorage.log`, and the server.
fn log_of(page: &'static str) -> (String, Server) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        let srv = serve(move |path| match path {
            "/" => Reply::new(200, Some("text/html; charset=utf-8"), format!("<!doctype html><script>localStorage.log = ''; function log(t) {{ localStorage.log += t + ';' }} addEventListener('message', function (e) {{ log(e.data + '@' + (e.origin === location.origin ? 'same' : e.origin) + (e.source === document.querySelector('iframe').contentWindow ? '+source' : '')) }})</script>{page}")),
            "/set.js" => Reply::new(200, Some("text/javascript"), "localStorage.log += 'set.js;'"),
            "/src.html" => Reply::new(200, Some("text/html"), "<script>parent.postMessage('src', '*')</script>"),
            _ => Reply::new(404, Some("text/plain"), "no"),
        });
        let mut c = SessionConfig::new(&srv.url("/"));
        c.virtual_clock = true;
        c.eval = EvalLimits { max_steps: 5_000_000, ..Default::default() };
        c.page.quiet = Duration::from_millis(100);
        let mut s = Session::new(c);
        let r = s.run();
        assert_eq!(r.stop, SessionStop::Page(Stop::Settled), "{r:?}");
        (s.storage().get_item(false, &srv.url(""), "log").unwrap_or_default(), srv)
    }).unwrap().join().unwrap()
}

#[test]
fn a_parsed_srcdoc_is_the_document_of_the_frame() {
    // The origin and the base URL are those of the page. A document with no doctype is not in quirks mode. The iframe gets one `load`.
    let (log, srv) = log_of("<iframe onload=\"log('load')\" srcdoc=\"<p>hi &amp;amp; bye</p><script src=set.js></script><script>parent.postMessage(document.querySelector('p').textContent + ' ' + document.compatMode, '*')</script>\"></iframe>");
    assert_eq!(log.matches("load;").count(), 1, "{log}");
    assert!(log.contains("set.js;") && log.contains("hi & bye CSS1Compat@same+source;"), "{log}");
    assert_eq!(srv.hits("/set.js"), 1);
}

#[test]
fn a_script_sets_changes_and_removes_srcdoc() {
    let say = "function say(t) { return '<script>parent.postMessage(\"' + t + '\", \"*\")<\\/script>' }";
    let run = |body: &str| log_of(Box::leak(format!("<body><script>{say}; var f = document.createElement('iframe'); {body}</script>").into_boxed_str())).0;
    assert_eq!(run("f.srcdoc = say('a'); document.body.appendChild(f)"), "a@same+source;");
    assert_eq!(run("document.body.appendChild(f); f.setAttribute('srcdoc', say('b'))"), "b@same+source;");
    assert_eq!(run("f.srcdoc = say('a'); document.body.appendChild(f); setTimeout(function () { f.srcdoc = say('c') }, 50)"), "a@same+source;c@same+source;");
    // `srcdoc` wins over `src`. Its removal loads `src`.
    assert_eq!(run("f.src = '/src.html'; f.srcdoc = say('a'); document.body.appendChild(f); setTimeout(function () { f.removeAttribute('srcdoc') }, 50)"), "a@same+source;src@same+source;");
}

#[test]
fn a_message_reaches_a_srcdoc_frame() {
    let (log, _) = log_of("<iframe onload=\"this.contentWindow.postMessage('ping', '*')\" srcdoc=\"<script>onmessage = function (e) { parent.postMessage('got ' + e.data, '*') }</script>\"></iframe>");
    assert_eq!(log, "got ping@same+source;");
}

#[test]
fn a_sandbox_without_allow_scripts_runs_no_script() {
    // No script element, no handler attribute, no script of a nested `srcdoc` frame. All of them would write to the log.
    let inner = "<p>text</p><script src=set.js></script><script>parent.postMessage('inline', '*')</script><img src=/none.png onerror=&quot;parent.postMessage('handler', '*')&quot;><svg onload=&quot;parent.postMessage('svg', '*')&quot;></svg><iframe srcdoc='<script>top.postMessage(&quot;nested&quot;, &quot;*&quot;)</script>'></iframe>";
    for sandbox in ["", "allow-same-origin", "allow-forms allow-popups"] {
        let (log, srv) = log_of(Box::leak(format!("<iframe sandbox=\"{sandbox}\" onload=\"log('load')\" srcdoc=\"{inner}\"></iframe>").into_boxed_str()));
        assert_eq!(log, "load;", "{sandbox}");
        assert_eq!(srv.hits("/set.js"), 0, "{sandbox}");
    }
}

#[test]
fn a_sandbox_without_allow_same_origin_has_an_opaque_origin() {
    let probe = "<script>var r; try { localStorage.log += 'stolen;'; r = 'open' } catch (e) { r = e.name } parent.postMessage(r + ' ' + origin, '*')</script>";
    let run = |sandbox: &str| log_of(Box::leak(format!("<iframe sandbox=\"{sandbox}\" srcdoc=\"{probe}\"></iframe>").into_boxed_str())).0;
    assert_eq!(run("allow-scripts"), "SecurityError null@null+source;");
    assert_eq!(run("ALLOW-SCRIPTS\tallow-forms"), "SecurityError null@null+source;");
    let both = run("allow-scripts allow-same-origin");
    assert!(both.contains("stolen;") && both.contains("@same+source;"), "{both}");
}

#[test]
fn the_window_of_a_frame_is_its_content_box() {
    let run = |style: &str| log_of(Box::leak(format!("<body><script>var f = document.createElement('iframe'); f.style.cssText = '{style}'; document.body.appendChild(f); f.offsetWidth; f.srcdoc = '<script>parent.postMessage(innerWidth + \"x\" + innerHeight, \"*\")<\\/script>'</script>").into_boxed_str())).0;
    assert_eq!(run("width: 200px; height: 100px"), "200x100@same+source;");
    assert_eq!(run("width: 200px; height: 100px; box-sizing: border-box"), "196x96@same+source;");
    assert_eq!(run("width: 200px; height: 100px; box-sizing: border-box; border: 0; padding: 5px"), "190x90@same+source;");
}
