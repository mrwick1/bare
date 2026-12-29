//! The content of an iframe for an agent (`docs/internal/iframe-snapshot.md`, option C): the iframe line names its frame, and `snapshot`,
//! `find`, `read` and `act` work on it with `frame=` (a ref from a frame needs none). Two servers on two ports are two origins. Offline
//! and headless: the pages are served on loopback.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;

struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    id: u64,
}

impl Server {
    fn start() -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (stdin, stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let mut s = Server { child, stdin, stdout, id: 0 };
        s.ask("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}));
        writeln!(s.stdin, "{}", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).unwrap();
        s
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        writeln!(self.stdin, "{}", json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})).unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    /// The text of a call, and whether it failed.
    fn call(&mut self, name: &str, args: Value) -> (String, bool) {
        let r = self.ask("tools/call", json!({"name": name, "arguments": args}));
        (r["result"]["content"][0]["text"].as_str().unwrap().to_string(), r["result"]["isError"] == true)
    }

    fn tool(&mut self, name: &str, args: Value) -> String {
        let (text, err) = self.call(name, args);
        assert!(!err, "{name}: {text}");
        text
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A server whose pages come from `route(path)`; `None` is a 404. Gives its origin.
fn serve(route: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> String {
    let (listener, route) = (std::net::TcpListener::bind("127.0.0.1:0").unwrap(), Arc::new(route));
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut c in listener.incoming().flatten() {
            let route = route.clone();
            std::thread::spawn(move || {
                let (mut head, mut b) = (Vec::new(), [0u8; 1]);
                while !head.ends_with(b"\r\n\r\n") && c.read(&mut b).unwrap_or(0) == 1 {
                    head.push(b[0]);
                }
                let head = String::from_utf8_lossy(&head).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, body) = match route(&path) {
                    Some(b) => (200, b),
                    None => (404, "no".into()),
                };
                let _ = write!(c, "HTTP/1.1 {status} X\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}", body.len());
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

/// A form with a label, a button and a link, and a line that the button changes.
const FORM: &str = "<!doctype html><title>pay</title><body><label for=n>Card name</label><input id=n>\
    <button id=b onclick=\"document.getElementById('out').textContent='paid:'+document.getElementById('n').value\">Pay</button>\
    <a href=/next>Next</a><p id=out>idle</p></body>";

/// Two origins: `a` serves the parent pages and a copy of the form; `b` serves the form for the cross-origin frame.
fn origins() -> (String, String) {
    let b = serve(|p| match p {
        "/form" => Some(FORM.into()),
        "/next" => Some("<!doctype html><title>n</title><body><p>Moved on</p><button>Back</button></body>".into()),
        _ => None,
    });
    let other = b.clone();
    let a = serve(move |p| match p {
        "/same" => Some("<!doctype html><title>top</title><body><h1>Shop</h1><button>Top button</button><iframe src=/form title=Pay width=400 height=300></iframe></body>".into()),
        "/cross" => Some(format!("<!doctype html><title>top</title><body><h1>Shop</h1><button>Top button</button><iframe src={other}/form title=Pay width=400 height=300></iframe></body>")),
        "/nested" => Some("<!doctype html><title>top</title><body><h1>Shop</h1><iframe src=/mid title=Mid width=500 height=400></iframe></body>".into()),
        // The inner frame is made by a script: a child page whose markup holds an iframe does not load (see the PR, "noticed").
        "/mid" => Some("<!doctype html><title>mid</title><body><p>Middle</p><button>Mid button</button><script>var f=document.createElement('iframe');f.src='/form';f.setAttribute('title','Inner');f.width=400;f.height=300;document.body.appendChild(f)</script></body>".into()),
        // The parent covers the frame with a fixed overlay, or puts it below the fold.
        "/covered" => Some("<!doctype html><title>top</title><body><h1>Shop</h1><iframe src=/form title=Pay width=400 height=300></iframe><div id=veil style=\"position:fixed;left:0;top:0;width:100%;height:100%\"></div></body>".into()),
        // A frame that has only attributes for its size, and one that has none (300 by 150).
        "/attrs" => Some("<!doctype html><title>top</title><body><iframe id=fr src=/form title=Pay width=300 height=200></iframe><iframe id=bare src=/form title=Bare></iframe></body>".into()),
        "/fold" => Some("<!doctype html><title>top</title><body><div style=\"height:3000px\">Long</div><iframe src=/form title=Pay width=400 height=300></iframe></body>".into()),
        "/nested_covered" => Some("<!doctype html><title>top</title><body><iframe src=/mid title=Mid width=500 height=400></iframe><div id=veil style=\"position:fixed;left:0;top:0;width:100%;height:100%\"></div></body>".into()),
        "/broken" => Some("<!doctype html><title>top</title><body><iframe src=/missing title=Gone width=300 height=100></iframe></body>".into()),
        "/form" => Some(FORM.into()),
        "/next" => Some("<!doctype html><title>n</title><body><p>Moved on</p></body>".into()),
        _ => None,
    });
    (a, b)
}

fn open(s: &mut Server, url: &str) {
    s.tool("open", json!({"session": "t", "url": url, "snapshot": false, "timeout_ms": 30000}));
}

/// `open` that does not wait for the page to be ready: a page with a frame in a frame is not ready within 30 s (the open waits for the
/// whole time limit), and the test needs only its frames.
fn open_now(s: &mut Server, url: &str) {
    s.tool("open", json!({"session": "t", "url": url, "snapshot": false, "timeout_ms": 1500}));
}

/// The ref of the first line that holds `what`.
fn ref_of(snap: &str, what: &str) -> String {
    let line = snap.lines().find(|l| l.contains(what)).unwrap_or_else(|| panic!("no {what} in\n{snap}"));
    line.trim_start().trim_start_matches('*').split(']').next().unwrap().trim_start_matches('[').to_string()
}

/// Fill the field of the frame and click its button, then read the line that the click changed.
fn pay(s: &mut Server, frame: &str) {
    let snap = s.tool("snapshot", json!({"session": "t", "frame": frame}));
    assert!(snap.contains("textbox \"Card name\""), "{snap}");
    // A ref from a frame needs no frame in act.
    let field = ref_of(&snap, "textbox \"Card name\"");
    let button = ref_of(&snap, "button \"Pay\"");
    s.tool("act", json!({"session": "t", "op": "fill", "ref": field, "text": "4242", "snapshot": false}));
    // The diff after an act on a ref of a frame is the diff of that frame.
    let diff = s.tool("act", json!({"session": "t", "op": "click", "ref": button}));
    assert!(diff.contains("paid:4242"), "{diff}");
    let text = s.tool("read", json!({"session": "t", "frame": frame}));
    assert!(text.contains("paid:4242"), "{text}");
    let snap = s.tool("snapshot", json!({"session": "t", "frame": frame}));
    assert!(snap.contains("= \"4242\""), "{snap}");
}

#[test]
fn a_same_origin_frame_is_named_and_its_form_works() {
    let (a, _) = origins();
    let mut s = Server::start();
    open(&mut s, &format!("{a}/same"));
    let top = s.tool("snapshot", json!({"session": "t"}));
    assert!(top.contains("iframe \"Pay\" (frame=f1)"), "{top}");
    // The default outline stays one line for the frame.
    assert!(!top.contains("Card name"), "{top}");
    pay(&mut s, "f1");
    // The top page did not change.
    let top = s.tool("read", json!({"session": "t"}));
    assert!(!top.contains("paid:"), "{top}");
}

#[test]
fn a_cross_origin_frame_is_named_and_its_form_works() {
    let (a, _) = origins();
    let mut s = Server::start();
    open(&mut s, &format!("{a}/cross"));
    let top = s.tool("snapshot", json!({"session": "t"}));
    assert!(top.contains("iframe \"Pay\" (frame=f1)"), "{top}");
    pay(&mut s, "f1");
}

#[test]
fn act_and_find_take_a_frame_with_a_locator() {
    let (a, _) = origins();
    let mut s = Server::start();
    open(&mut s, &format!("{a}/cross"));
    let found = s.tool("find", json!({"session": "t", "frame": "f1", "label": "Card name"}));
    let field = ref_of(&found, "textbox");
    s.tool("act", json!({"session": "t", "op": "fill", "frame": "f1", "loc": "label=\"Card name\"", "text": "7", "snapshot": false}));
    // The step line form of a frame is the same.
    let steps = s.tool("run_steps", json!({"steps": format!("open {a}/cross\nfill frame=f1 label=\"Card name\" \"8\"\nexpect frame=f1 label=\"Card name\" value=\"8\"\n"), "report": true}));
    assert!(steps.contains("\"ok\":true") || steps.contains("\"ok\": true"), "{steps}");
    let snap = s.tool("snapshot", json!({"session": "t", "frame": "f1"}));
    assert!(snap.contains(&format!("[{field}] textbox \"Card name\" = \"7\"")), "{snap}");
}

#[test]
fn frames_opens_a_frame_under_its_line() {
    let (a, _) = origins();
    let mut s = Server::start();
    open(&mut s, &format!("{a}/cross"));
    for want in ["f1", "all"] {
        let snap = s.tool("snapshot", json!({"session": "t", "frames": want}));
        let lines: Vec<&str> = snap.lines().collect();
        let at = lines.iter().position(|l| l.contains("iframe \"Pay\"")).unwrap_or_else(|| panic!("{snap}"));
        assert!(lines[at + 1].starts_with(' ') && lines[at + 1].contains("textbox \"Card name\""), "{snap}");
        assert!(snap.contains("button \"Top button\""), "{snap}");
    }
    // Refs from the opened lines work.
    let snap = s.tool("snapshot", json!({"session": "t", "frames": "f1"}));
    let field = ref_of(&snap, "textbox \"Card name\"");
    s.tool("act", json!({"session": "t", "op": "fill", "ref": field, "text": "x", "snapshot": false}));
    let snap = s.tool("snapshot", json!({"session": "t", "frame": "f1"}));
    assert!(snap.contains("= \"x\""), "{snap}");
}

#[test]
fn a_frame_in_a_frame_has_a_path_and_unique_refs() {
    let (a, _) = origins();
    let mut s = Server::start();
    open_now(&mut s, &format!("{a}/nested"));
    let top = s.tool("snapshot", json!({"session": "t"}));
    assert!(top.contains("iframe \"Mid\" (frame=f1)"), "{top}");
    let mid = s.tool("snapshot", json!({"session": "t", "frame": "f1"}));
    assert!(mid.contains("iframe \"Inner\" (frame=f1>f1)"), "{mid}");
    let all = s.tool("snapshot", json!({"session": "t", "frames": "all"}));
    assert!(all.contains("textbox \"Card name\""), "{all}");
    pay(&mut s, "f1>f1");
    let refs: Vec<&str> = all.lines().filter_map(|l| l.trim_start().strip_prefix('[')).filter_map(|l| l.split(']').next()).collect();
    let mut unique = refs.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(refs.len(), unique.len(), "{all}");
}

#[test]
fn a_ref_of_a_frame_is_stale_after_the_frame_navigates_and_not_after_the_parent_renders() {
    let (a, _) = origins();
    let mut s = Server::start();
    open(&mut s, &format!("{a}/same"));
    let snap = s.tool("snapshot", json!({"session": "t", "frame": "f1"}));
    let (link, field) = (ref_of(&snap, "link \"Next\""), ref_of(&snap, "textbox \"Card name\""));
    // The parent renders again: the ref of the frame stays valid.
    s.tool("snapshot", json!({"session": "t"}));
    s.tool("act", json!({"session": "t", "op": "fill", "ref": &field, "text": "1", "snapshot": false}));
    // The frame navigates.
    s.tool("act", json!({"session": "t", "op": "click", "ref": link, "snapshot": false}));
    let moved = s.tool("snapshot", json!({"session": "t", "frame": "f1"}));
    assert!(!moved.contains("Card name"), "{moved}");
    let (text, err) = s.call("act", json!({"session": "t", "op": "fill", "ref": field, "text": "2", "snapshot": false}));
    assert!(err && text.contains("older page"), "{text}");
}

#[test]
fn a_frame_that_failed_says_so_and_an_unknown_frame_is_an_error() {
    let (a, _) = origins();
    let mut s = Server::start();
    open(&mut s, &format!("{a}/broken"));
    let top = s.tool("snapshot", json!({"session": "t"}));
    assert!(top.contains("(frame=f1, failed)"), "{top}");
    let (text, err) = s.call("snapshot", json!({"session": "t", "frame": "f1"}));
    assert!(err && text.contains("frame f1"), "{text}");
    let (text, err) = s.call("snapshot", json!({"session": "t", "frame": "f9"}));
    assert!(err && text.contains("frame f9"), "{text}");
    let (text, err) = s.call("snapshot", json!({"session": "t", "frame": "one"}));
    assert!(err && text.contains("not a frame"), "{text}");
}

/// The click on the Pay button of `frame`, and the failure it gives. The button is found in the frame, then clicked by ref.
fn click_pay(s: &mut Server, frame: &str) -> (String, bool) {
    let snap = s.tool("snapshot", json!({"session": "t", "frame": frame, "full": true}));
    let button = ref_of(&snap, "button \"Pay\"");
    s.call("act", json!({"session": "t", "op": "click", "ref": button, "snapshot": false}))
}

#[test]
fn a_click_in_a_frame_that_the_parent_covers_fails_as_covered_and_the_child_does_not_run() {
    let (a, _) = origins();
    let mut s = Server::start();
    open(&mut s, &format!("{a}/covered"));
    let (text, err) = click_pay(&mut s, "f1");
    assert!(err && text.contains("covered"), "{text}");
    let read = s.tool("read", json!({"session": "t", "frame": "f1"}));
    assert!(read.contains("idle") && !read.contains("paid:"), "{read}");
    // The same page with the overlay gone: the click goes through.
    s.tool("eval", json!({"session": "t", "js": "document.getElementById('veil').remove()"}));
    let (text, err) = click_pay(&mut s, "f1");
    assert!(!err, "{text}");
    let read = s.tool("read", json!({"session": "t", "frame": "f1"}));
    assert!(read.contains("paid:"), "{read}");
}

#[test]
fn a_frame_below_the_fold_is_scrolled_into_view_for_the_click() {
    let (a, _) = origins();
    let mut s = Server::start();
    open(&mut s, &format!("{a}/fold"));
    let (text, err) = click_pay(&mut s, "f1");
    assert!(!err, "{text}");
    let read = s.tool("read", json!({"session": "t", "frame": "f1"}));
    assert!(read.contains("paid:"), "{read}");
}

#[test]
fn a_click_in_a_frame_in_a_frame_that_the_top_page_covers_fails_as_covered() {
    let (a, _) = origins();
    let mut s = Server::start();
    open_now(&mut s, &format!("{a}/nested_covered"));
    let (text, err) = click_pay(&mut s, "f1>f1");
    assert!(err && text.contains("covered"), "{text}");
    let read = s.tool("read", json!({"session": "t", "frame": "f1>f1"}));
    assert!(read.contains("idle") && !read.contains("paid:"), "{read}");
}

#[test]
fn a_frame_with_size_attributes_lays_out_at_that_size_and_takes_a_click() {
    let (a, _) = origins();
    let mut s = Server::start();
    open(&mut s, &format!("{a}/attrs"));
    let size = |s: &mut Server, id: &str| s.tool("eval", json!({"session": "t", "js": format!("var r=document.getElementById('{id}').getBoundingClientRect();r.width+'x'+r.height")}));
    // With the border of 2 pixels that an iframe has in the UA style sheet.
    assert_eq!(size(&mut s, "fr"), "304x204");
    // No attribute: the default of the HTML standard.
    assert_eq!(size(&mut s, "bare"), "304x154");
    let (text, err) = click_pay(&mut s, "f1");
    assert!(!err, "{text}");
    let read = s.tool("read", json!({"session": "t", "frame": "f1"}));
    assert!(read.contains("paid:"), "{read}");
}
