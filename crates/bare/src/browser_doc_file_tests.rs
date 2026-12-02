//! Tests of the `file:` document (`docs/internal/design-opaque-documents.md`, section 6, PR d1): the URL and path rules, the file root, and a file
//! page in a session. The file root of a session is process wide, so every session test shares one folder with its own file names. The rules that
//! need another root (or none) call `read_in`. Windows is not run: `windows_path` is a plain function that these tests run on any system.

use crate::browser_doc_file::{OFF, path_of, read_in, url_path, windows_path};
use crate::browser_fetch_tests::big;
use crate::browser_loader::Input;
use crate::browser_session::*;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

/// A new empty folder, and its real path.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bare-doc-file-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// The shared file root of the session tests. The first call sets it for the process.
pub(crate) fn shared_root() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = scratch("shared");
        crate::browser_doc_file::set_root(&dir);
        dir
    })
}

pub(crate) fn url_of(path: &Path) -> String {
    format!("file://{}", path.display())
}

pub(crate) fn cfg(url: &str) -> SessionConfig {
    let mut c = SessionConfig::new(url);
    c.virtual_clock = true;
    c.page.quiet = Duration::from_millis(100);
    c
}

pub(crate) fn js(s: &mut Session, src: &str) -> String {
    s.browser().expect("a document").script_text(src).expect("the script ran").1
}

pub(crate) fn settled(r: SessionResult) {
    assert_eq!(r.stop, SessionStop::Page(crate::Stop::Settled), "{r:?}");
}

fn why(r: Result<(Vec<u8>, &'static str), String>) -> String {
    r.err().expect("refused")
}

#[test]
fn the_path_of_a_file_url_follows_the_url_rules() {
    assert_eq!(url_path("file:///a/b%20c.html?x=1#f"), Ok("/a/b%20c.html"));
    assert_eq!(url_path("file://localhost/a"), Ok("/a"));
    assert_eq!(url_path("FILE://LOCALHOST/a"), Ok("/a"));
    assert!(url_path("file://server/share/a").unwrap_err().contains("host"));
    assert!(url_path("file:/a").is_err() && url_path("file:a").is_err() && url_path("file://").is_err());
    assert_eq!(path_of("file:///a/b%20c.html").unwrap(), PathBuf::from("/a/b c.html"));
    assert_eq!(path_of("file:///a/./b/../c/d.html").unwrap(), PathBuf::from("/a/c/d.html"));
    assert_eq!(path_of("file:///../../etc/x").unwrap(), PathBuf::from("/etc/x"), ".. stops at the root");
    assert!(path_of("file:///a%2fb").unwrap_err().contains("slash"));
    assert!(path_of("file:///a%2Fb").is_err());
    assert!(path_of("file:///a%00b").unwrap_err().contains("NUL"));
    assert!(path_of("file:///a/%2e%2e/b").unwrap_err().contains("dot"));
    assert!(path_of("file:///a/%2E/b").is_err());
}

#[test]
fn the_windows_rules_refuse_drive_relative_streams_devices_and_the_extended_prefix() {
    assert_eq!(windows_path("/C:/Users/x/a.html").as_deref(), Ok("C:\\Users\\x\\a.html"));
    assert_eq!(windows_path("/c:/a/b c.html").as_deref(), Ok("c:\\a\\b c.html"));
    for bad in ["/C:x/a", "/a/b", "/C:", "//?/C:/a", "/C:/a\\b", "/C:/a.html:stream", "/C:/dir/CON", "/C:/dir/nul.txt", "/C:/COM1", "/C:/lpt9.html", "/C:/a.", "/C:/a "] {
        // `/C:` alone is the drive root: it has no file name, and the root check refuses it later.
        if bad == "/C:" {
            assert!(windows_path(bad).is_ok());
            continue;
        }
        assert!(windows_path(bad).is_err(), "{bad}");
    }
    assert!(windows_path("/C:/COM0/a").is_ok() && windows_path("/C:/console/a").is_ok());
}

#[test]
fn a_file_under_the_root_reads_with_its_type_and_the_rest_is_refused() {
    let root = scratch("rules");
    let given = Some(root.clone());
    std::fs::write(root.join("a.html"), "<p>a</p>").unwrap();
    std::fs::write(root.join("b c.txt"), "hello").unwrap();
    std::fs::write(root.join("x.bin"), "binary").unwrap();
    std::fs::write(root.join("big.html"), "x".repeat(100)).unwrap();
    std::fs::create_dir(root.join("dir.html")).unwrap();
    let outside = scratch("outside");
    std::fs::write(outside.join("secret.html"), "secret").unwrap();

    let ok = read_in(given.clone(), &url_of(&root.join("a.html")), 1000).unwrap();
    assert_eq!((ok.0.as_slice(), ok.1), (&b"<p>a</p>"[..], "text/html"));
    let ok = read_in(given.clone(), &format!("{}/b%20c.txt?q#f", url_of(&root)), 1000).unwrap();
    assert_eq!((ok.0.as_slice(), ok.1), (&b"hello"[..], "text/plain"));
    assert!(why(read_in(None, &url_of(&root.join("a.html")), 1000)).contains("--file-root") && why(read_in(None, "file:///x.html", 10)).contains("BARE_FILE_ROOT"), "{OFF}");
    assert!(why(read_in(given.clone(), &url_of(&outside.join("secret.html")), 1000)).contains("outside"));
    assert!(why(read_in(given.clone(), &format!("{}/../{}/secret.html", url_of(&root), outside.file_name().unwrap().to_str().unwrap()), 1000)).contains("outside"), "a .. that leaves the root");
    assert!(why(read_in(given.clone(), &url_of(&root.join("nothing.html")), 1000)).contains("does not exist"));
    assert!(why(read_in(given.clone(), &url_of(&root.join("dir.html")), 1000)).contains("regular file"), "a folder");
    assert!(why(read_in(given.clone(), &url_of(&root), 1000)).contains("regular file"), "the root itself");
    assert!(why(read_in(given.clone(), &url_of(&root.join("x.bin")), 1000)).contains(".bin"), "a type that is no page");
    assert!(why(read_in(given.clone(), &url_of(&root.join("big.html")), 50)).contains("too big"));
    assert!(read_in(given.clone(), &url_of(&root.join("big.html")), 100).is_ok(), "exactly the limit");
    assert!(why(read_in(Some(root.join("missing")), &url_of(&root.join("a.html")), 1000)).contains("not a folder"));
    assert!(why(read_in(given, "file://server/share/a.html", 1000)).contains("host"));
}

#[cfg(unix)]
#[test]
fn a_symlink_that_leaves_the_root_and_a_fifo_are_refused() {
    let root = scratch("links");
    let outside = scratch("links-outside");
    std::fs::write(outside.join("secret.html"), "secret").unwrap();
    std::os::unix::fs::symlink(outside.join("secret.html"), root.join("link.html")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("dirlink")).unwrap();
    std::fs::write(root.join("real.html"), "real").unwrap();
    std::os::unix::fs::symlink(root.join("real.html"), root.join("inside.html")).unwrap();
    let given = Some(root.clone());
    assert!(why(read_in(given.clone(), &url_of(&root.join("link.html")), 1000)).contains("outside"), "a file link");
    assert!(why(read_in(given.clone(), &url_of(&root.join("dirlink/secret.html")), 1000)).contains("outside"), "a folder link");
    assert_eq!(read_in(given.clone(), &url_of(&root.join("inside.html")), 1000).unwrap().0, b"real", "a link that stays inside is fine");
    // A FIFO must not make the read wait for a writer.
    if std::process::Command::new("mkfifo").arg(root.join("pipe.html")).status().is_ok_and(|s| s.success()) {
        assert!(why(read_in(given, &url_of(&root.join("pipe.html")), 1000)).contains("regular file"));
    }
}

#[test]
fn a_file_page_opens_with_an_opaque_origin_and_its_scripts_run() {
    big(|| {
        let root = shared_root();
        std::fs::write(root.join("page one.html"), "<title>one</title><p id=p>file page</p><script>window.ran = location.href</script>").unwrap();
        let url = url_of(&root.join("page one.html")).replace(' ', "%20");
        let mut s = Session::new(cfg(&url));
        settled(s.run());
        assert_eq!(js(&mut s, "document.getElementById('p').textContent + '|' + document.title"), "file page|one");
        assert_eq!(js(&mut s, "location.href"), url);
        assert_eq!(js(&mut s, "window.ran"), url);
        assert_eq!(js(&mut s, "location.origin + '|' + location.protocol"), "null|file:");
        for expr in ["localStorage.getItem('a')", "document.cookie", "new BroadcastChannel('c')"] {
            assert_eq!(js(&mut s, &format!("try {{ {expr}; 'ok' }} catch (e) {{ e.name }}")), "SecurityError", "{expr}");
        }
    });
}

#[test]
fn a_text_file_shows_as_text_and_the_page_of_a_missing_file_fails_with_a_reason() {
    big(|| {
        let root = shared_root();
        std::fs::write(root.join("note.txt"), "plain <b>text</b>").unwrap();
        let mut s = Session::new(cfg(&url_of(&root.join("note.txt"))));
        settled(s.run());
        assert_eq!(js(&mut s, "document.body.textContent + '|' + (document.querySelector('b') ? 'b' : 'none')"), "plain <b>text</b>|none");
        let mut s = Session::new(cfg(&url_of(&root.join("gone.html"))));
        assert!(matches!(s.run().stop, SessionStop::LoadFailed(w) if w.contains("does not exist")));
        let mut s = Session::new(cfg("file:///etc/hostname"));
        assert!(matches!(s.run().stop, SessionStop::LoadFailed(w) if w.contains("outside the file root")));
    });
}

#[test]
fn a_file_page_links_to_a_file_page_by_a_relative_reference_and_back() {
    big(|| {
        let root = shared_root();
        std::fs::create_dir_all(root.join("site/sub")).unwrap();
        std::fs::write(root.join("site/index.html"), "<a id=down href='sub/two.html#part'>two</a><a id=data href='data:text/html,<p>d</p>'>d</a><a id=blank href='about:blank'>b</a><a id=out href='../../../etc/hostname'>o</a><p id=p>index</p>").unwrap();
        std::fs::write(root.join("site/sub/two.html"), "<a id=up href='../index.html'>up</a><p id=p>two</p>").unwrap();
        let index = url_of(&root.join("site/index.html"));
        let mut s = Session::new(cfg(&index));
        settled(s.run());
        // A link to a sibling file: the path joins, and the fragment stays.
        settled(s.resume(&[Input::Click("#down")]));
        assert_eq!(js(&mut s, "location.href"), url_of(&root.join("site/sub/two.html")) + "#part");
        assert_eq!(js(&mut s, "document.getElementById('p').textContent"), "two");
        settled(s.resume(&[Input::Click("#up")]));
        assert_eq!(js(&mut s, "location.href"), index);
        // A `data:` target stays refused, `about:blank` goes.
        settled(s.resume(&[Input::Click("#data")]));
        assert_eq!(js(&mut s, "location.href"), index);
        // `..` stops at the root of the path: `/etc/hostname` is outside the file root, so the load fails and the page stays.
        let r = s.resume(&[Input::Click("#out")]);
        assert!(matches!(r.stop, SessionStop::LoadFailed(ref w) if w.contains("outside")), "{r:?}");
    });
}

#[test]
fn a_file_page_goes_to_about_blank_and_back() {
    big(|| {
        let root = shared_root();
        std::fs::write(root.join("home.html"), "<a id=b href='about:blank'>b</a><p id=p>home</p>").unwrap();
        let home = url_of(&root.join("home.html"));
        let mut s = Session::new(cfg(&home));
        settled(s.run());
        settled(s.resume(&[Input::Click("#b")]));
        assert_eq!(js(&mut s, "location.href"), "about:blank");
        let _ = s.browser().unwrap().history_go(-1);
        settled(s.resume(&[]));
        assert_eq!(js(&mut s, "location.href + '|' + document.getElementById('p').textContent"), format!("{home}|home"));
        // Reload builds the file page again from the file.
        std::fs::write(root.join("home.html"), "<p id=p>changed</p>").unwrap();
        settled(s.navigate(None));
        assert_eq!(js(&mut s, "document.getElementById('p').textContent"), "changed");
    });
}

#[test]
fn a_page_that_is_not_a_file_page_never_gets_a_file_document() {
    big(|| {
        let root = shared_root();
        std::fs::write(root.join("secret.html"), "<p id=s>secret</p>").unwrap();
        let url = url_of(&root.join("secret.html"));
        let lim = SessionLimits::default();
        let load = |from: Option<&str>, frame: bool| load_document(&mut bare_net::http::Client::new(), &url, from, None, &lim, std::time::Instant::now() + Duration::from_secs(5), None, false, None, frame);
        assert!(load(None, false).is_ok(), "the address bar");
        assert!(load(Some(&url), false).is_ok(), "a file page");
        for from in ["http://a.test/", "https://a.test/x", "about:blank", "data:text/html,x"] {
            assert!(load(Some(from), false).err().expect("refused").contains("only from the address bar"), "{from}");
        }
        assert!(load(Some(&url), true).is_err(), "a frame");
        // The same from a session of an http page: a link and a script do not start it.
        let srv = crate::resources::test_server::serve({
            let url = url.clone();
            move |p| match p {
                "/" => crate::resources::test_server::Reply::new(200, Some("text/html"), format!("<a id=l href='{url}'>x</a><iframe src='{url}'></iframe><p id=p>http</p>")),
                _ => crate::resources::test_server::Reply::new(404, Some("text/plain"), "no"),
            }
        });
        let mut s = Session::new(cfg(&srv.url("/")));
        settled(s.run());
        settled(s.resume(&[Input::Click("#l")]));
        js(&mut s, &format!("try {{ location.href = '{url}' }} catch (e) {{}}"));
        settled(s.resume(&[]));
        assert_eq!(js(&mut s, "document.getElementById('p').textContent"), "http", "still the http page");
        assert_eq!(js(&mut s, "document.querySelector('iframe').contentDocument === null ? 'none' : 'has'"), "none");
    });
}

#[test]
fn the_file_base_joins_a_sibling_and_the_client_refuses_it_before_any_lookup() {
    let base = crate::browser_doc_url::doc_url("file:///a/b%20c/index.html?x=1#f").unwrap();
    assert_eq!((base.host.as_str(), base.path.as_str()), (bare_url::FILE_HOST, "/a/b%20c/index.html"));
    assert_eq!(base.join("../s/app.js").unwrap().path, "/a/s/app.js");
    assert!(crate::browser_doc_url::is_opaque(&base));
    assert!(crate::browser_doc_url::doc_url("file://server/share/a.html").is_err());
    let mut c = bare_net::http::Client::new();
    let err = c.send_once(&bare_net::http::Request::get(&base), 1000).err().expect("refused");
    assert_eq!(bare_net::cause::describe(&*err).split(':').next(), Some("blocked"));
}
