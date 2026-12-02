//! `open` and `emulate` with device fields: the page reads the values back in JavaScript and in media queries, and the request carries the
//! emulated `User-Agent`. The server writes the `User-Agent` of each request into its page.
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

/// A page that shows the `User-Agent` of its own request, and a style rule for each media feature.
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
                let ua = head.lines().find_map(|l| l.strip_prefix("User-Agent: ").or_else(|| l.strip_prefix("user-agent: "))).unwrap_or("none");
                let body = format!("<!doctype html><title>t</title><style>#m {{ color: blue }} @media (prefers-color-scheme: dark) {{ #m {{ color: red }} }}</style><p id=m>seen-ua={ua}</p>");
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    format!("http://127.0.0.1:{port}/")
}

const PIXEL: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.7632.6 Mobile Safari/537.36";

#[test]
fn a_phone_preset_reads_back_and_the_request_carries_its_user_agent() {
    let url = serve();
    let mut s = Server::start();
    let (r, err) = s.call("open", json!({"url": url, "timeout_ms": 3000, "device": "Pixel 7"}));
    assert!(!err, "{r}");
    assert_eq!(s.eval("[innerWidth, innerHeight, devicePixelRatio, screen.width, screen.height, navigator.maxTouchPoints, navigator.userAgentData.mobile].join()"), "412,839,2.625,412,915,5,true");
    assert_eq!(s.eval("matchMedia('(pointer: coarse)').matches + ',' + matchMedia('(hover: none)').matches + ',' + matchMedia('(min-resolution: 2dppx)').matches + ',' + matchMedia('(max-width: 500px)').matches"), "true,true,true,true");
    assert_eq!(s.eval("document.getElementById('m').textContent"), format!("seen-ua={PIXEL}"));
    assert_eq!(s.eval("navigator.userAgent"), PIXEL);
}

#[test]
fn fields_override_the_preset_and_dark_mode_reaches_the_style_rules() {
    let url = serve();
    let mut s = Server::start();
    let (r, err) = s.call("open", json!({"url": url, "timeout_ms": 3000, "device": "iPhone 15", "color_scheme": "dark", "width": 500, "has_touch": false}));
    assert!(!err, "{r}");
    assert_eq!(s.eval("[innerWidth, matchMedia('(prefers-color-scheme: dark)').matches, matchMedia('(pointer: fine)').matches, typeof navigator.userAgentData].join()"), "500,true,true,undefined");
    assert_eq!(s.eval("getComputedStyle(document.getElementById('m')).color"), "rgb(255, 0, 0)");
}

#[test]
fn emulate_changes_a_live_session_and_a_new_open_starts_clean() {
    let url = serve();
    let mut s = Server::start();
    let (r, err) = s.call("emulate", json!({"color_scheme": "dark"}));
    assert!(err && r.contains("no live session"), "{r}");
    let (r, err) = s.call("open", json!({"url": url, "timeout_ms": 3000}));
    assert!(!err, "{r}");
    assert_eq!(s.eval("matchMedia('(prefers-color-scheme: dark)').matches + ',' + innerWidth"), "false,1280");
    s.eval("var log = []; matchMedia('(prefers-color-scheme: dark)').onchange = e => log.push(e.matches); 0");
    let (r, err) = s.call("emulate", json!({"color_scheme": "dark", "width": 600}));
    assert!(!err, "{r}");
    let v: Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["emulation"]["color_scheme"], "dark");
    assert_eq!(v["emulation"]["width"], 600);
    // Two lists are live: the one of the first `eval` and the one with the handler. Both flip.
    assert_eq!(v["change_events"], 2);
    assert!(v.get("reload_to_apply").is_none(), "{r}");
    assert_eq!(s.eval("log.join() + '|' + innerWidth + '|' + getComputedStyle(document.getElementById('m')).color"), "true|600|rgb(255, 0, 0)");
    // A field that is left out stays; null clears it.
    let (r, _) = s.call("emulate", json!({"device": "Pixel 7"}));
    let v: Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["emulation"]["color_scheme"], "dark");
    assert_eq!(v["reload_to_apply"], json!(["user_agent", "is_mobile", "has_touch"]));
    assert_eq!(s.eval("navigator.maxTouchPoints + ',' + devicePixelRatio"), "5,2.625");
    let (r, _) = s.call("emulate", json!({"color_scheme": null}));
    assert_eq!(serde_json::from_str::<Value>(&r).unwrap()["emulation"]["color_scheme"], "no-preference");
    // An `open` starts a new session: it has the emulation of its own arguments only.
    let (r, err) = s.call("open", json!({"url": url, "timeout_ms": 3000}));
    assert!(!err, "{r}");
    assert_eq!(s.eval("matchMedia('(prefers-color-scheme: dark)').matches + ',' + devicePixelRatio"), "false,1");
    let (r, _) = s.call("emulate", json!({"device": "Pixel 7", "color_scheme": "dark"}));
    assert!(!r.is_empty());
    let (r, _) = s.call("emulate", json!({"reset": true}));
    let v: Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["emulation"]["user_agent"], Value::Null);
    assert_eq!(v["emulation"]["has_touch"], false);
    assert_eq!(s.eval("matchMedia('(pointer: fine)').matches + ',' + devicePixelRatio + ',' + innerWidth"), "true,1,412"); // the size stays on reset (design 4.2)
}

#[test]
fn a_bad_value_is_an_error_that_names_the_field() {
    let mut s = Server::start();
    for (args, word) in [
        (json!({"url": "http://127.0.0.1:1/", "device": "Nokia 3310"}), "unknown device"),
        (json!({"url": "http://127.0.0.1:1/", "color_scheme": "blue"}), "color_scheme"),
        (json!({"url": "http://127.0.0.1:1/", "device_scale_factor": 99}), "device_scale_factor"),
        (json!({"url": "http://127.0.0.1:1/", "user_agent": "a\r\nX-Evil: 1"}), "user_agent"),
        (json!({"url": "http://127.0.0.1:1/", "is_mobile": "yes"}), "is_mobile"),
    ] {
        let (r, err) = s.call("open", args);
        assert!(err && r.contains(word), "{word}: {r}");
    }
}
