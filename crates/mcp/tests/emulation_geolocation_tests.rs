//! `open` and `emulate` with `geolocation` and `geolocation_permission`: the page reads the position through `navigator.geolocation`, a granted
//! and a denied permission, and a live change that reaches a watcher.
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

/// A local page: a loopback origin is a secure context.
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
                let body = "<!doctype html><title>t</title><p id=m>hello</p>";
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    format!("http://127.0.0.1:{port}/")
}

/// What `getCurrentPosition` gives, as text. The call returns a promise: `eval` waits for it.
const READ: &str = "new Promise(r => navigator.geolocation.getCurrentPosition(p => r('ok:' + p.coords.latitude + ',' + p.coords.longitude + ',' + p.coords.accuracy), e => r('err:' + e.code + ':' + e.message)))";
const QUERY: &str = "navigator.permissions.query({name: 'geolocation'}).then(s => s.state)";

#[test]
fn a_position_reads_back_with_the_permission_granted() {
    let url = serve();
    let mut s = Server::start();
    let (r, err) = s.call("open", json!({"url": url, "timeout_ms": 3000, "geolocation": {"latitude": 51.5, "longitude": -0.12, "accuracy": 10}}));
    assert!(!err, "{r}");
    assert_eq!(s.eval(READ), "ok:51.5,-0.12,10");
    assert_eq!(s.eval(QUERY), "granted");
    // A new open with no field starts clean: no permission, error code 1.
    let (r, err) = s.call("open", json!({"url": url, "timeout_ms": 3000}));
    assert!(!err, "{r}");
    assert_eq!(s.eval(READ), "err:1:User denied Geolocation");
    assert_eq!(s.eval(QUERY), "prompt");
}

#[test]
fn emulate_changes_the_position_and_the_permission_of_a_live_page() {
    let url = serve();
    let mut s = Server::start();
    let (r, err) = s.call("open", json!({"url": url, "timeout_ms": 3000}));
    assert!(!err, "{r}");
    s.eval("window.log = []; navigator.geolocation.watchPosition(p => log.push(p.coords.latitude), e => log.push('e' + e.code)); 0");
    let (r, err) = s.call("emulate", json!({"geolocation": {"latitude": 1.5, "longitude": 2.5}}));
    assert!(!err, "{r}");
    let v: Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["emulation"]["geolocation"], json!({"latitude": 1.5, "longitude": 2.5, "accuracy": 0.0}));
    assert!(v.get("reload_to_apply").is_none(), "{r}");
    assert_eq!(s.eval(READ), "ok:1.5,2.5,0");
    let (r, _) = s.call("emulate", json!({"geolocation_permission": "denied"}));
    assert_eq!(serde_json::from_str::<Value>(&r).unwrap()["emulation"]["geolocation_permission"], "denied");
    assert_eq!(s.eval(READ), "err:1:User denied Geolocation");
    // The position stays, and granted with it gives it back. null clears the position: granted, no position, code 2.
    s.call("emulate", json!({"geolocation_permission": "granted", "geolocation": null}));
    assert_eq!(s.eval(READ), "err:2:Position unavailable");
    assert_eq!(s.eval("log.join()"), "e1,1.5,e1,e2", "the watcher got every change");
}

#[test]
fn a_bad_position_is_an_error_that_names_the_field() {
    let mut s = Server::start();
    for (args, word) in [
        (json!({"url": "http://127.0.0.1:1/", "geolocation": {"latitude": 91, "longitude": 0}}), "geolocation"),
        (json!({"url": "http://127.0.0.1:1/", "geolocation": {"latitude": 0}}), "geolocation"),
        (json!({"url": "http://127.0.0.1:1/", "geolocation": {"latitude": 0, "longitude": 0, "accuracy": -1}}), "geolocation"),
        (json!({"url": "http://127.0.0.1:1/", "geolocation_permission": "maybe"}), "geolocation_permission"),
    ] {
        let (r, err) = s.call("open", args);
        assert!(err && r.contains(word), "{word}: {r}");
    }
}
