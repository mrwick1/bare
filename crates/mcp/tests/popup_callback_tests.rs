#[path = "../../drive/tests/common/mod.rs"]
mod common;

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server(Child, ChildStdin, BufReader<ChildStdout>);

impl Server {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp"))
            .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        Self(child, stdin, BufReader::new(stdout))
    }

    fn call(&mut self, name: &str, arguments: Value) -> String {
        writeln!(self.1, "{}", json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}})).unwrap();
        let mut line = String::new();
        self.2.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], 1, "{reply}");
        let result = &reply["result"];
        assert_ne!(result["isError"], true, "{reply}");
        result["content"][0]["text"].as_str().unwrap().to_string()
    }

    fn click(&mut self, session: &str, id: &str) -> String {
        self.call("act", json!({"session":session,"op":"click","loc":format!("css=\"#{id}\""),"snapshot":false}))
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

const POPUP: &str = r#"
<p>Popup</p>
<script>window.onInitialLoad = !!window.opener</script>
<button id="send" onclick="const data = {value:'signed in'}; opener.postMessage(data, {targetOrigin:location.origin}); data.value='changed'">Send</button>
<button id="wrong" onclick="opener.postMessage({value:'wrong'}, 'https://wrong.invalid')">Wrong</button>
<a id="replace" href="/popup?next">Replace popup</a>
"#;

fn pages(_: &str, path: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    if let Some(url) = path.strip_prefix("/redirect?to=") {
        return (302, "text/html", url.as_bytes().to_vec());
    }
    let kind = match path {
        "/popup-coop" | "/opener-coop" => "text/html\r\nCross-Origin-Opener-Policy: same-origin",
        "/popup-sandbox" => "text/html\r\nContent-Security-Policy: sandbox allow-scripts",
        _ => "text/html",
    };
    let html = if path.starts_with("/popup") {
        POPUP
    } else {
        r#"
<p id="status">pending</p>
<script>
window.received = 0;
addEventListener('message', e => {
    window.received++;
    document.querySelector('#status').textContent =
        e.origin === location.origin && e.source === null ? e.data.value : 'wrong sender';
});
</script>
<button id="popup" onclick="open('/popup')">Open popup</button>
<button id="noopener" onclick="open('/popup', '_blank', 'width=400 NoOpener')">No opener</button>
<button id="noreferrer" onclick="open('/popup', '_blank', 'noreferrer')">No referrer</button>
<button id="coop" onclick="open('/popup-coop')">Opener policy</button>
<button id="sandbox" onclick="open('/popup-sandbox')">Sandbox</button>
<button id="cross">Cross origin</button>
<a id="blank" href="/popup" target="_blank">Blank</a>
<a id="replace" href="/next">Replace opener</a>
"#
    };
    (200, kind, html.as_bytes().to_vec())
}

#[test]
fn popup_callback_delivers_a_clone_to_the_opening_document() {
    let origin = common::serve_route(pages);
    let mut s = Server::start();
    s.call("open", json!({"url":origin}));
    assert!(s.click("main", "popup").contains("opened tab: main~2"));
    s.eval("main", "location.hash = 'same-document'");
    assert_eq!(s.eval("main~2", "onInitialLoad"), "true");
    assert_eq!(s.eval("main~2", "try { opener.document; } catch (e) { e.name; }"), "SecurityError");
    assert_eq!(s.eval("main~2", "const b = new ArrayBuffer(8); try { opener.postMessage(b, '*', [b]); } catch (e) { e.name + ':' + b.byteLength; }"), "DataCloneError:8");
    s.click("main~2", "wrong");
    s.click("main~2", "send");
    s.call("act", json!({"op":"wait","loc":"text=\"signed in\"","text":"visible"}));
    assert_eq!(s.eval("main", "received"), "1");
    s.click("main", "replace");
    assert_eq!(s.eval("main~2", "opener.closed"), "true");
    s.click("main~2", "send");
    assert_eq!(s.eval("main", "received"), "0");
    assert!(s.click("main", "popup").contains("opened tab: main~3"));
    s.click("main~3", "replace");
    assert_eq!(s.eval("main~3", "window.opener === null"), "true");
    assert!(s.click("main", "popup").contains("opened tab: main~4"));
    s.call("close", json!({}));
    s.call("open", json!({"url":origin}));
    assert_eq!(s.eval("main~4", "opener.closed"), "true");
    s.click("main~4", "send");
    assert_eq!(s.eval("main", "received"), "0");
}

#[test]
fn ineligible_popups_have_no_opener() {
    let origin = common::serve_route(pages);
    let cross = common::serve_route(pages);
    let mut s = Server::start();
    s.call("open", json!({"url":origin}));
    s.eval("main", &format!("document.querySelector('#cross').onclick = () => open('{cross}/popup')"));
    for (index, button) in ["cross", "noopener", "noreferrer", "blank", "coop", "sandbox"].into_iter().enumerate() {
        let tab = format!("main~{}", index + 2);
        assert!(s.click("main", button).contains(&format!("opened tab: {tab}")));
        assert_eq!(s.eval(&tab, "window.opener === null && !onInitialLoad"), "true");
    }
    s.eval("main", &format!("document.querySelector('#cross').onclick = () => open('/redirect?to={cross}/popup')"));
    assert!(s.click("main", "cross").contains("opened tab: main~8"));
    assert_eq!(s.eval("main~8", "window.opener === null && !onInitialLoad"), "true");
    s.call("open", json!({"url":format!("{origin}/opener-coop"),"session":"isolated"}));
    assert!(s.click("isolated", "popup").contains("opened tab: isolated~2"));
    assert_eq!(s.eval("isolated~2", "window.opener === null && !onInitialLoad"), "true");
}
