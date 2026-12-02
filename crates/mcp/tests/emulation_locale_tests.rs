//! `open` and `emulate` with `locale` and `timezone`: the page reads the values back in JavaScript, and the request carries the emulated
//! `Accept-Language`, also to a local server. The server writes the `Accept-Language` of each request into its page.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server { child: Child, input: ChildStdin, output: BufReader<ChildStdout>, id: u64 }
impl Server {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self { child, input, output, id: 0 }
    }
    fn call(&mut self, name: &str, arguments: Value) -> (String, bool) {
        self.id += 1;
        writeln!(self.input, "{}", json!({"jsonrpc":"2.0", "id":self.id, "method":"tools/call", "params":{"name":name,"arguments":arguments}})).unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], self.id, "{reply}");
        let r = &reply["result"];
        (r["content"][0]["text"].as_str().unwrap_or_default().to_string(), r["isError"] == true)
    }
    fn eval(&mut self, js: &str) -> String {
        self.call("eval", json!({"js": js})).0
    }
}
impl Drop for Server {
    fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
}

/// A page that shows the `Accept-Language` of its own request.
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut head = Vec::new();
                let mut b = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut b) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => head.extend_from_slice(&b[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&head).to_string();
                let lang = head.lines().find_map(|l| l.strip_prefix("Accept-Language: ").or_else(|| l.strip_prefix("accept-language: "))).unwrap_or("none");
                let body = format!("<!doctype html><title>t</title><p id=m>seen-lang={lang}</p>");
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    format!("http://127.0.0.1:{port}/")
}

const HOURS: &str = "new Date(Date.UTC(2026, 0, 15, 12, 0, 0)).getHours() + ':' + new Date(Date.UTC(2026, 0, 15, 12, 0, 0)).getMinutes()";

#[test]
fn a_locale_and_a_timezone_reach_the_page_and_the_request() {
    let url = serve();
    let mut s = Server::start();
    let (r, err) = s.call("open", json!({"url": url, "timeout_ms": 3000, "locale": "fr-CA", "timezone": "Asia/Kolkata"}));
    assert!(!err, "{r}");
    assert_eq!(s.eval("document.getElementById('m').textContent"), "seen-lang=fr-CA,fr;q=0.9");
    assert_eq!(s.eval("navigator.language + '|' + navigator.languages.join('+')"), "fr-CA|fr-CA+fr");
    assert_eq!(s.eval(HOURS), "17:30");
    assert_eq!(s.eval("Intl.DateTimeFormat().resolvedOptions().timeZone"), "Asia/Kolkata");
    // A new open with no field starts clean: the machine zone, no header to a local server.
    let (r, err) = s.call("open", json!({"url": url, "timeout_ms": 3000}));
    assert!(!err, "{r}");
    assert_eq!(s.eval("document.getElementById('m').textContent + '|' + navigator.language"), "seen-lang=none|en-US");
}

#[test]
fn emulate_changes_the_locale_and_the_timezone_of_a_live_page_at_once() {
    let url = serve();
    let mut s = Server::start();
    let (r, err) = s.call("open", json!({"url": url, "timeout_ms": 3000}));
    assert!(!err, "{r}");
    let machine = s.eval(HOURS);
    s.eval("var n = 0; addEventListener('languagechange', () => n++); 0");
    let (r, err) = s.call("emulate", json!({"locale": "en-gb", "timezone": "America/New_York"}));
    assert!(!err, "{r}");
    let v: Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["emulation"]["locale"], "en-GB", "the tag is made canonical");
    assert_eq!(v["emulation"]["timezone"], "America/New_York");
    assert!(v.get("reload_to_apply").is_none(), "{r}");
    assert_eq!(s.eval(HOURS), "7:0");
    assert_eq!(s.eval("n + '|' + navigator.language"), "1|en-GB");
    // The next request carries the header. A reload is a new document: the fields stay, as the session has them.
    let (r, err) = s.call("open", json!({"url": url, "timeout_ms": 3000, "locale": "en-GB"}));
    assert!(!err, "{r}");
    assert_eq!(s.eval("document.getElementById('m').textContent"), "seen-lang=en-GB,en;q=0.9");
    let (r, _) = s.call("emulate", json!({"locale": null, "timezone": null}));
    let v: Value = serde_json::from_str(&r).unwrap();
    assert_eq!((&v["emulation"]["locale"], &v["emulation"]["timezone"]), (&Value::Null, &Value::Null));
    assert_eq!(s.eval(HOURS), machine);
}

#[test]
fn a_bad_locale_or_timezone_is_an_error_that_names_the_field() {
    let mut s = Server::start();
    for (args, word) in [
        (json!({"url": "http://127.0.0.1:1/", "timezone": "Mars/Olympus"}), "timezone"),
        (json!({"url": "http://127.0.0.1:1/", "locale": "not a tag"}), "locale"),
        (json!({"url": "http://127.0.0.1:1/", "locale": 5}), "locale"),
    ] {
        let (r, err) = s.call("open", args);
        assert!(err && r.contains(word), "{word}: {r}");
    }
}
