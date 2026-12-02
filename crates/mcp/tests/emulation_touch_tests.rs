//! `act click`, `act dblclick` and `act hover` on a page with touch emulation (`open` with `device`), and on a page with a mouse. The page
//! logs its pointer, touch and mouse events into `window.log`.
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

const PAGE: &str = "<!doctype html><title>t</title><body style='margin:0'><button id=go style='position:absolute;left:10px;top:10px;width:100px;height:40px'>go</button><script>
window.log = [];
['pointerdown','pointerup','touchstart','touchend','mousedown','mouseup','click','dblclick','mousemove','pointermove','pointerover','mouseover'].forEach(function (t) {
  document.addEventListener(t, function (e) { log.push(e.type + (e.pointerType ? ':' + e.pointerType : '')); }, true);
});
</script>";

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
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{PAGE}", PAGE.len());
            });
        }
    });
    format!("http://127.0.0.1:{port}/")
}

fn log(s: &mut Server) -> String {
    s.eval("var l = log.join(','); log.length = 0; l")
}

#[test]
fn a_click_on_a_phone_is_a_tap_and_a_hover_sends_nothing() {
    let url = serve();
    let mut s = Server::start();
    let (r, err) = s.call("open", json!({"url": url, "timeout_ms": 3000, "device": "Pixel 7"}));
    assert!(!err, "{r}");
    let (r, err) = s.call("act", json!({"op": "click", "loc": "css=\"#go\"", "snapshot": false}));
    assert!(!err, "{r}");
    assert_eq!(log(&mut s), "pointerdown:touch,touchstart,pointerup:touch,touchend,mousedown,mouseup,click:touch");
    let (r, err) = s.call("act", json!({"op": "dblclick", "loc": "css=\"#go\"", "snapshot": false}));
    assert!(!err, "{r}");
    assert_eq!(log(&mut s), "pointerdown:touch,touchstart,pointerup:touch,touchend,mousedown,mouseup,click:touch,pointerdown:touch,touchstart,pointerup:touch,touchend,mousedown,mouseup,click:touch,dblclick");
    let (r, err) = s.call("act", json!({"op": "hover", "loc": "css=\"#go\"", "snapshot": false}));
    assert!(!err, "{r}");
    assert_eq!(log(&mut s), "");
}

#[test]
fn a_click_on_a_desktop_page_is_still_a_mouse_click() {
    let url = serve();
    let mut s = Server::start();
    let (r, err) = s.call("open", json!({"url": url, "timeout_ms": 3000}));
    assert!(!err, "{r}");
    let (r, err) = s.call("act", json!({"op": "click", "loc": "css=\"#go\"", "snapshot": false}));
    assert!(!err, "{r}");
    let l = log(&mut s);
    assert!(l.contains("pointerdown:mouse") && l.contains("mousedown") && l.ends_with("click:mouse") && !l.contains("touch"), "{l}");
    assert_eq!(s.eval("typeof TouchEvent"), "undefined");
}
