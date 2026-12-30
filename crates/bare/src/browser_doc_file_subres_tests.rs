//! Tests of the files that a `file:` page loads (`docs/internal/design-opaque-documents.md`, section 6.2, PR d2): a classic script, a style sheet, an
//! `@import` and a picture are read under the file root. A module, an `import()`, a worker, `fetch`, XHR and a preload are refused. A page that is not a
//! `file:` page never reads a file. `READ_LOG` lists every file that `read_in` opened, so a test shows that a file was not read by its absence there.

use crate::browser_doc_file::READ_LOG;
use crate::browser_doc_file_tests::{cfg, js, settled, shared_root, url_of};
use crate::browser_fetch_tests::big;
use crate::browser_session::*;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};
use std::sync::atomic::AtomicUsize;

/// A 3 x 2 red PNG.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAMAAAACCAIAAAASFvFNAAAAEElEQVR4nGP4z8AAQQxwFgBB0gX7h/C5SAAAAABJRU5ErkJggg==";

fn png() -> Vec<u8> {
    crate::images::data_url(&format!("data:image/png;base64,{PNG}")).unwrap()
}

/// A folder of the shared root with the given files, as `(folder, files)`.
fn site(name: &str, files: &[(&str, &[u8])]) -> std::path::PathBuf {
    let dir = shared_root().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    for (f, body) in files {
        std::fs::write(dir.join(f), body).unwrap();
    }
    dir
}

/// Was a file with this name opened by `read_in` in this process? The names of the tests are unique.
fn was_read(name: &str) -> bool {
    READ_LOG.lock().unwrap().iter().any(|p| p.file_name().is_some_and(|n| n == name))
}

fn diagnostics(r: &SessionResult) -> String {
    r.pages.iter().flat_map(|p| p.diagnostics.iter()).cloned().collect::<Vec<_>>().join("\n")
}

#[test]
fn a_file_page_loads_its_relative_script_style_and_import() {
    big(|| {
        let dir = site(
            "sub-ok",
            &[
                ("index.html", b"<link rel=stylesheet href=a.css><p id=p>x</p><script src=a.js></script>"),
                ("a.css", b"@import 'b.css'; #p { color: rgb(1, 2, 3) }"),
                ("b.css", b"#p { width: 77px }"),
                ("a.js", b"window.ran = 'a.js:' + document.getElementById('p').textContent;"),
            ],
        );
        let mut s = Session::new(cfg(&url_of(&dir.join("index.html"))));
        let r = s.run();
        assert_eq!(r.pages[0].load_errors, 0, "{}", diagnostics(&r));
        assert_eq!(r.pages[0].css.loaded, 2, "{:?}", r.pages[0].css);
        settled(r);
        assert_eq!(js(&mut s, "window.ran"), "a.js:x");
        assert_eq!(js(&mut s, "var c = getComputedStyle(document.getElementById('p')); c.color + '|' + c.width"), "rgb(1, 2, 3)|77px");
    });
}

#[test]
fn a_file_script_outside_the_root_or_of_a_wrong_type_does_not_run() {
    big(|| {
        let dir = site(
            "sub-refused",
            &[("index.html", b"<script src='../../../../etc/hostname.js'></script><script src=notes.txt></script><script src=missing.js></script><script src=ok.js></script>"), ("notes.txt", b"window.txt = 1"), ("ok.js", b"window.ok = 1")],
        );
        let mut s = Session::new(cfg(&url_of(&dir.join("index.html"))));
        let r = s.run();
        assert_eq!(r.pages[0].load_errors, 3, "{}", diagnostics(&r));
        let all = diagnostics(&r);
        assert!(all.contains("outside the file root") && all.contains("not JavaScript") && all.contains("does not exist"), "{all}");
        settled(r);
        assert_eq!(js(&mut s, "typeof window.txt + '|' + window.ok"), "undefined|1");
    });
}

#[test]
fn a_file_page_refuses_a_module_an_import_a_worker_fetch_and_xhr() {
    big(|| {
        let dir = site(
            "sub-modules",
            &[
                ("index.html", b"<link rel=stylesheet href=font_face.css><script type=module src=mod_entry.js></script><script>window.out = []; \
                  import('./mod_dyn.js').catch(e => out.push('import:' + e.name));\
                  fetch('fetched.txt').catch(e => out.push('fetch:' + e.name));\
                  try { var x = new XMLHttpRequest(); x.open('GET', 'xhred.txt', false); x.send(); out.push('xhr:' + x.status) } catch (e) { out.push('xhr:' + e.name) }\
                  try { new Worker('worker_file.js') } catch (e) { out.push('worker:' + e.name) }\
                  </script>"),
                ("mod_entry.js", b"window.entry = 1"),
                ("mod_dyn.js", b"export default 1"),
                ("fetched.txt", b"secret"),
                ("xhred.txt", b"secret"),
                ("worker_file.js", b"postMessage(1)"),
                ("font_face.css", b"@font-face { font-family: f; src: url(face_font.woff2) }"),
                ("face_font.woff2", b"not a font"),
            ],
        );
        let mut s = Session::new(cfg(&url_of(&dir.join("index.html"))));
        let r = s.run();
        let all = diagnostics(&r);
        assert!(all.contains("module script is not loaded from a file: page"), "{all}");
        settled(r);
        assert_eq!(js(&mut s, "typeof window.entry"), "undefined");
        let out = js(&mut s, "out.join()");
        assert!(out.contains("import:") && out.contains("fetch:TypeError") && out.contains("xhr:"), "{out}");
        for name in ["mod_entry.js", "mod_dyn.js", "fetched.txt", "xhred.txt", "worker_file.js", "face_font.woff2"] {
            assert!(!was_read(name), "{name} was read");
        }
    });
}

#[test]
fn a_page_that_is_not_a_file_page_never_reads_a_file() {
    big(|| {
        let dir = site("sub-never", &[("secret_http.js", b"window.leak = 'http'"), ("secret_data.js", b"window.leak = 'data'"), ("secret_blank.js", b"window.leak = 'blank'"), ("secret_redirect.js", b"window.leak = 'redirect'"), ("secret_img.png", &png())]);
        let (js_url, png_url) = (url_of(&dir.join("secret_http.js")), url_of(&dir.join("secret_img.png")));
        // An http page asks for the file by its real URL, by the synthetic base and by a redirect.
        let target = url_of(&dir.join("secret_redirect.js"));
        let server = serve(move |path| match path {
            "/" => Reply::new(
                200,
                Some("text/html"),
                format!("<script src='{js_url}'></script><script src='http://file.invalid{}'></script><script src='/redir.js'></script><img src='{png_url}'><img src='http://file.invalid{}'>", dir_path(&js_url), dir_path(&png_url)),
            ),
            "/redir.js" => Reply::new(302, None, "").header("Location", &target),
            _ => Reply::new(404, None, ""),
        });
        let mut s = Session::new(cfg(&server.url("/")));
        let r = s.run();
        assert_eq!(js(&mut s, "String(window.leak)"), "undefined", "{}", diagnostics(&r));
        // A `data:` page and `about:blank` are opaque documents with no file rights.
        let data = format!("data:text/html,<script src='{}'></script><script src='http://file.invalid{}'></script>", url_of(&dir.join("secret_data.js")), dir_path(&url_of(&dir.join("secret_data.js"))));
        let mut s = Session::new(cfg(&data));
        let _ = s.run();
        assert_eq!(js(&mut s, "String(window.leak)"), "undefined");
        let mut s = Session::new(cfg("about:blank"));
        let _ = s.run();
        let blank = format!("var s = document.createElement('script'); s.src = '{}'; document.head.appendChild(s); var t = document.createElement('script'); t.src = 'http://file.invalid{}'; document.head.appendChild(t); 0", url_of(&dir.join("secret_blank.js")), dir_path(&url_of(&dir.join("secret_blank.js"))));
        js(&mut s, &blank);
        let _ = s.resume(&[]);
        assert_eq!(js(&mut s, "String(window.leak)"), "undefined");
        for name in ["secret_http.js", "secret_data.js", "secret_blank.js", "secret_redirect.js", "secret_img.png"] {
            assert!(!was_read(name), "{name} was read");
        }
    });
}

/// The path part of a `file://` URL.
fn dir_path(url: &str) -> &str {
    url.strip_prefix("file://").unwrap()
}

#[test]
fn a_picture_loads_from_a_file_page_and_only_from_one() {
    let dir = site("sub-pic", &[("pic.png", &png()), ("pic.txt", b"not a picture")]);
    let url = url_of(&dir.join("pic.png"));
    let file_doc = bare_url::Url { path: dir_path(&url_of(&dir.join("index.html"))).into(), ..bare_url::Url::parse("http://file.invalid/").unwrap() };
    let http_doc = bare_url::Url::parse("http://example.com/").unwrap();
    let used = std::sync::Arc::new(AtomicUsize::new(0));
    let mut client = bare_net::http::Client::new();
    let got = crate::images::load(&mut client, &url, None, &used, Some(&file_doc), false).expect("a picture");
    assert_eq!((got.0, got.1), (3, 2));
    assert!(crate::images::load(&mut client, &url, None, &used, Some(&http_doc), false).is_none());
    assert!(crate::images::load(&mut client, &url, None, &used, None, false).is_none());
    // A file outside the root does not load.
    let out = "file:///etc/hostname".to_string();
    assert!(crate::images::load(&mut client, &out, None, &used, Some(&file_doc), false).is_none());
    assert!(!was_read("hostname"));
}

#[test]
fn an_img_and_a_css_background_of_a_file_page_load_and_so_does_a_picture_file_opened_alone() {
    big(|| {
        let dir = site(
            "sub-page-pic",
            &[("index.html", b"<img id=i src=pic.png><div id=d style='width:5px;height:5px;background:url(pic.png)'></div>"), ("pic.png", &png())],
        );
        let mut p = Page::open_cfg(SessionConfig::new(&url_of(&dir.join("index.html"))), (100, 100)).unwrap();
        let _ = p.wait_load(std::time::Duration::from_secs(5));
        for _ in 0..5 {
            p.settle_images();
            p.tick();
        }
        let b = p.browser().unwrap();
        let v = b.run_script("document.getElementById('i').naturalWidth + '|' + document.getElementById('i').complete").unwrap();
        assert_eq!(b.it.display(v), "3|true");
        assert_eq!((p.images.done, p.images.failed), (2, 0));
        // A picture file as the document: the page that Bare builds for it holds an `<img>` of the file.
        let mut p = Page::open_cfg(SessionConfig::new(&url_of(&dir.join("pic.png"))), (100, 100)).unwrap();
        let _ = p.wait_load(std::time::Duration::from_secs(5));
        for _ in 0..5 {
            p.settle_images();
            p.tick();
        }
        assert_eq!((p.images.done, p.images.failed), (1, 0));
    });
}

#[test]
fn a_file_path_decodes_in_a_subresource_as_in_a_document() {
    big(|| {
        let dir = site("sub dir", &[("index.html", b"<script src='my%20script.js'></script>"), ("my script.js", b"window.ran = 'spaced'")]);
        let url = url_of(&dir.join("index.html")).replace(' ', "%20");
        let mut s = Session::new(cfg(&url));
        settled(s.run());
        assert_eq!(js(&mut s, "window.ran"), "spaced");
    });
}
