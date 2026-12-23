//! A tab that a page opens shares the live `localStorage` and cookies of its opener: a write, a removal or a clear in one tab shows
//! in the other at once. Each tab keeps its own `sessionStorage`, which starts as a copy.
#[path = "../../drive/tests/common/mod.rs"]
mod common;

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server(Child, ChildStdin, BufReader<ChildStdout>);

impl Server {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        Self(child, stdin, BufReader::new(stdout))
    }

    fn call(&mut self, name: &str, arguments: Value) -> String {
        writeln!(self.1, "{}", json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}})).unwrap();
        let mut line = String::new();
        self.2.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_ne!(reply["result"]["isError"], true, "{reply}");
        reply["result"]["content"][0]["text"].as_str().unwrap().to_string()
    }

    fn eval(&mut self, session: &str, js: &str) -> String {
        self.call("eval", json!({"session":session,"js":js}))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn pages(_: &str, _: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    (200, "text/html", br#"<p>tab</p><button id="open" onclick="open('/')">Open</button>
<script>window.seen = []; addEventListener('storage', e => seen.push([e.key, e.oldValue, e.newValue, e.url === location.href, e.storageArea === localStorage, e instanceof StorageEvent].join(',')))</script>"#.to_vec())
}

/// The `storage` events that session `session` got, read after its page ran its turns for a while.
fn seen(s: &mut Server, session: &str) -> String {
    s.eval(session, "new Promise(r => setTimeout(() => r(seen.join(' ')), 200))")
}

#[test]
fn a_tab_shares_live_local_storage_and_cookies_with_its_opener() {
    let origin = common::serve_route(pages);
    let mut s = Server::start();
    s.call("open", json!({"url":origin}));
    s.eval("main", "localStorage.setItem('before', '1'); sessionStorage.setItem('s', 'opener'); document.cookie = 'c=1'");
    assert!(s.call("act", json!({"session":"main","op":"click","loc":"css=\"#open\"","snapshot":false})).contains("opened tab: main~2"));
    assert_eq!(s.eval("main~2", "localStorage.getItem('before') + '|' + sessionStorage.getItem('s') + '|' + document.cookie"), "1|opener|c=1");
    s.eval("main", "localStorage.setItem('after', '2'); document.cookie = 'd=2'");
    assert_eq!(s.eval("main~2", "localStorage.getItem('after') + '|' + document.cookie"), "2|c=1; d=2");
    s.eval("main~2", "localStorage.setItem('back', '3'); sessionStorage.setItem('s', 'tab')");
    assert_eq!(s.eval("main", "localStorage.getItem('back') + '|' + sessionStorage.getItem('s')"), "3|opener");
    s.eval("main", "localStorage.clear()");
    assert_eq!(s.eval("main~2", "String(localStorage.length)"), "0");
}

#[test]
fn a_write_in_one_tab_fires_storage_events_in_the_other() {
    let origin = common::serve_route(pages);
    let mut s = Server::start();
    s.call("open", json!({"url":origin}));
    assert!(s.call("act", json!({"session":"main","op":"click","loc":"css=\"#open\"","snapshot":false})).contains("opened tab: main~2"));
    s.eval("main", "localStorage.setItem('k', 'a'); localStorage.setItem('k', 'a'); localStorage.setItem('k', 'b'); sessionStorage.setItem('s', '1')");
    assert_eq!(seen(&mut s, "main~2"), "k,,a,true,true,true k,a,b,true,true,true");
    s.eval("main~2", "localStorage.removeItem('k'); localStorage.removeItem('nope'); localStorage.setItem('j', '1'); localStorage.clear(); localStorage.clear()");
    assert_eq!(seen(&mut s, "main"), "k,b,,true,true,true j,,1,true,true,true ,,,true,true,true");
    assert_eq!(seen(&mut s, "main~2"), "k,,a,true,true,true k,a,b,true,true,true");
}
