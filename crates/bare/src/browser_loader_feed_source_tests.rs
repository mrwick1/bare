//! The style pass at the start of a turn reads only the style sources: `<style>`, `<link>` and `<base>` elements (their attributes and
//! text), the sheets that are supplied, the window and the page URL. A change of anything else must not start a pass, and a change of one
//! of them must, wherever the node comes in.

use crate::browser::*;
use crate::browser_fetch::{FetchConfig, FetchLimits};
use crate::browser_loader::*;
use crate::browser_loader_tests::{big, quick};
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::resources::test_server::{Reply, Server, serve};
use bare_html::tree;
use bare_net::http::Client;

const PAGE: &str = "<html><head><link rel=stylesheet href=/a.css><style>p { color: blue }</style></head>\
    <body><div id=d><p id=t>x</p><section><span>y</span></section></div><div id=h></div><link id=off rel=stylesheet href=/off.css media=print>\
    <link id=dis rel=stylesheet href=/dis.css disabled><link id=rl rel=x href=/rl.css></body></html>";

fn start() -> (Server, Browser) {
    let srv = serve(|_| Reply::new(200, Some("text/css"), "p { color: red }"));
    let mut b = Browser::new(tree::parse(PAGE), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    b.use_virtual_clock();
    b.configure_fetch(FetchConfig { base_url: Some(srv.url("/page.html")), client: Client::new(), limits: FetchLimits::default() }).unwrap();
    b.run_page(PageConfig { url: srv.url("/page.html"), client: Client::new(), limits: quick(), fetch: None });
    (srv, b)
}

fn turn(b: &mut Browser) -> CssStats {
    b.resume_page(Client::new(), quick(), &[]).css
}

/// The passes that the script `js` starts (in the turns after it), with the page that it ran on.
fn passes(js: &str) -> (usize, Server) {
    passes_after("0", js)
}

/// The same, after the script `setup` and its turns.
fn passes_after(setup: &str, js: &str) -> (usize, Server) {
    let (srv, mut b) = start();
    b.run_script(setup).unwrap();
    for _ in 0..3 {
        turn(&mut b);
    }
    let before = turn(&mut b).feeds;
    b.run_script(js).unwrap_or_else(|e| panic!("{js}: {e:?}"));
    let mut after = 0;
    for _ in 0..3 {
        after = turn(&mut b).feeds;
    }
    (after - before, srv)
}

#[test]
fn a_change_that_touches_no_style_source_starts_no_pass() {
    big(|| {
        for js in [
            "document.getElementById('t').firstChild.data = 'changed'",
            "document.getElementById('t').textContent = 'again'",
            "document.getElementById('t').className = 'c'",
            "document.getElementById('t').setAttribute('data-x', '1')",
            "document.getElementById('t').style.transform = 'rotate(1deg)'",
            "document.getElementById('d').appendChild(document.createElement('div'))",
            "var x = document.createElement('div'); x.innerHTML = '<p>a</p><ul><li>b</li></ul>'; document.getElementById('d').appendChild(x)",
            "document.getElementById('h').innerHTML = '<p>a</p><ul><li>b</li></ul>'",
            "document.getElementById('d').removeChild(document.getElementById('d').lastElementChild)",
            "document.getElementById('h').appendChild(document.getElementById('t'))",
            "document.getElementById('d').appendChild(document.getElementById('h').cloneNode(true))",
            "document.getElementById('d').attachShadow({mode: 'open'}).innerHTML = '<p>shadow</p>'",
        ] {
            let (n, _) = passes(js);
            assert_eq!(n, 0, "{js}");
        }
    });
}

/// `js` brings a source that the pass must see: it fetches `path` once.
fn sees(js: &str, path: &str) {
    let (n, srv) = passes(js);
    assert!(n > 0, "{js}: no pass");
    assert_eq!(srv.hits(path), 1, "{js}: {path}");
}

#[test]
fn a_link_that_comes_in_is_seen() {
    big(|| {
        sees("var l = document.createElement('link'); l.rel = 'stylesheet'; l.href = '/b.css'; document.head.appendChild(l)", "/b.css");
        sees("document.getElementById('h').innerHTML = '<section><div><link rel=stylesheet href=/b.css></div></section>'", "/b.css");
        sees("var d = document.createElement('div'); d.innerHTML = '<p><link rel=stylesheet href=/b.css></p>'; document.getElementById('d').appendChild(d.cloneNode(true))", "/b.css");
        sees("var d = document.createElement('div'); var s = document.createElement('section'); var l = document.createElement('link'); l.rel = 'stylesheet'; l.href = '/b.css'; s.appendChild(l); d.appendChild(s); document.body.appendChild(d)", "/b.css");
        sees("var l = document.createElement('link'); l.rel = 'stylesheet'; l.href = '/b.css'; var d = document.getElementById('d'); d.appendChild(l); document.getElementById('h').appendChild(l)", "/b.css");
        sees("var h = document.getElementById('h'); var s = h.attachShadow({mode: 'open'}); s.innerHTML = '<link rel=stylesheet href=/b.css>'", "/b.css");
    });
}

#[test]
fn a_link_that_comes_in_from_another_document_is_seen() {
    big(|| {
        sees("var d = document.implementation.createHTMLDocument(''); d.body.innerHTML = '<div><link rel=stylesheet href=/b.css></div>'; document.body.appendChild(document.adoptNode(d.body.firstChild))", "/b.css");
    });
}

#[test]
fn a_link_that_changes_is_seen() {
    big(|| {
        sees("document.getElementById('rl').rel = 'stylesheet'", "/rl.css");
        sees("document.getElementById('rl').setAttribute('rel', 'stylesheet')", "/rl.css");
        sees("document.getElementById('off').media = ''", "/off.css");
        sees("document.getElementById('off').removeAttribute('media')", "/off.css");
        sees("document.getElementById('dis').removeAttribute('disabled')", "/dis.css");
        sees("document.getElementById('dis').disabled = false", "/dis.css");
        sees("document.getElementById('rl').rel = 'stylesheet'; document.getElementById('rl').href = '/b.css'", "/b.css");
    });
}

#[test]
fn a_preload_is_seen() {
    big(|| {
        sees("var l = document.createElement('link'); l.rel = 'preload'; l.as = 'style'; l.href = '/p.css'; document.head.appendChild(l)", "/p.css");
        sees("document.getElementById('h').innerHTML = '<div><link rel=preload as=style href=/p.css></div>'", "/p.css");
        sees("var l = document.getElementById('rl'); l.rel = 'preload'; l.setAttribute('as', 'style')", "/rl.css");
    });
}

#[test]
fn the_text_of_a_style_is_seen() {
    big(|| {
        sees("document.querySelector('style').textContent = '@import \"/i.css\";'", "/i.css");
        sees("document.querySelector('style').insertBefore(document.createTextNode('@import \"/i.css\";'), document.querySelector('style').firstChild)", "/i.css");
        sees("document.querySelector('style').innerHTML = '@import \"/i.css\";'", "/i.css");
        sees("var s = document.createElement('style'); s.textContent = '@import \"/i.css\";'; document.getElementById('h').appendChild(s)", "/i.css");
        sees("var s = document.createElement('style'); s.textContent = '@import \"/i.css\";'; var d = document.createElement('div'); d.appendChild(s); document.getElementById('h').appendChild(d)", "/i.css");
    });
}

#[test]
fn a_base_is_seen() {
    big(|| {
        let (n, srv) = passes("var b = document.createElement('base'); b.href = '/sub/'; document.head.appendChild(b); var l = document.createElement('link'); l.rel = 'stylesheet'; l.href = 'z.css'; document.head.appendChild(l)");
        assert!(n > 0);
        assert_eq!(srv.hits("/sub/z.css"), 1);
        let (n, srv) = passes_after("var l = document.createElement('link'); l.rel = 'stylesheet'; l.href = 'z.css'; document.head.appendChild(l); var b = document.createElement('base'); b.id = 'bs'; b.href = '/sub/'; document.head.appendChild(b)", "document.getElementById('bs').setAttribute('href', '/sub2/')");
        assert!(n > 0);
        assert_eq!(srv.hits("/sub2/z.css"), 1);
    });
}
