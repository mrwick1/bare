//! Two clients in one process (section 11, test 7 of `design-shared-profiles.md`): the same session name, the same request id and the same
//! relative path. They do not meet.
use crate::client::{ClientOpts, serve};
use crate::host::Host;
use serde_json::{Value, json};
use std::io::{BufReader, Read, Write};
use std::sync::mpsc;

/// The input of a client: the bytes that the test sends. It ends when the test drops the sender.
struct In(mpsc::Receiver<Vec<u8>>, Vec<u8>);
impl Read for In {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.1.is_empty() {
            match self.0.recv() {
                Ok(v) => self.1 = v,
                Err(_) => return Ok(0),
            }
        }
        let n = buf.len().min(self.1.len());
        buf[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
}

/// The output of a client: each write goes to the test.
struct Out(mpsc::Sender<Vec<u8>>);
impl Write for Out {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let _ = self.0.send(b.to_vec());
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(crate) struct Client {
    tx: Option<mpsc::Sender<Vec<u8>>>,
    rx: mpsc::Receiver<Vec<u8>>,
    seen: Vec<u8>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Client {
    pub(crate) fn start(host: &std::sync::Arc<Host>, opts: ClientOpts) -> Client {
        let (tx, input) = mpsc::channel();
        let (output, rx) = mpsc::channel();
        let host = host.clone();
        let thread = std::thread::spawn(move || serve(host, BufReader::new(In(input, Vec::new())), Out(output), opts));
        Client { tx: Some(tx), rx, seen: Vec::new(), thread: Some(thread) }
    }

    fn send(&self, v: Value) {
        self.tx.as_ref().unwrap().send(format!("{v}\n").into_bytes()).unwrap();
    }

    /// The next reply line.
    fn line(&mut self) -> Value {
        loop {
            if let Some(at) = self.seen.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.seen.drain(..=at).collect();
                return serde_json::from_slice(&line).unwrap();
            }
            self.seen.extend(self.rx.recv_timeout(std::time::Duration::from_secs(30)).expect("a reply"));
        }
    }

    pub(crate) fn call(&mut self, id: u64, name: &str, arguments: Value) -> (String, bool) {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}}));
        let reply = self.line();
        assert_eq!(reply["id"], id, "{reply}");
        (reply["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string(), reply["result"]["isError"] == true)
    }

    pub(crate) fn end(mut self) {
        self.tx.take();
        self.thread.take().unwrap().join().unwrap();
    }
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "only the shared host has clients with their own folders, and it is Linux only")]
fn two_clients_with_one_session_name_one_request_id_and_one_relative_path_do_not_meet() {
    let root = std::env::temp_dir().join(format!("bare-mcp-two-clients-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (dir_a, dir_b) = (root.join("a"), root.join("b"));
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();
    let before = std::env::current_dir().unwrap();
    let host = Host::new();
    let mut a = Client::start(&host, ClientOpts { tag: "1-".into(), cwd: Some(dir_a.clone()), ..Default::default() });
    let mut b = Client::start(&host, ClientOpts { tag: "2-".into(), cwd: Some(dir_b.clone()), ..Default::default() });
    // The same session name (`main`) and the same request ids.
    for (c, who) in [(&mut a, "A"), (&mut b, "B")] {
        let (r, err) = c.call(1, "open", json!({"url": format!("data:text/html,<title>{who}</title><p>page {who}</p>"), "profile_mode": "memory", "timeout_ms": 3000}));
        assert!(!err, "{who}: {r}");
        let (r, err) = c.call(2, "eval", json!({"js": "document.title"}));
        assert!(!err && r.contains(who), "{who} sees {r}");
    }
    // Each client has its own saved state and its own relative path.
    let (r, err) = a.call(3, "save_state", json!({"name": "s", "file": "state.json"}));
    assert!(!err, "{r}");
    assert!(dir_a.join("state.json").exists() && !dir_b.join("state.json").exists());
    let (r, err) = b.call(3, "open", json!({"url": "data:text/html,<p>x</p>", "state": "s", "profile_mode": "memory"}));
    assert!(err && r.contains("no saved session named s"), "client B has no state of client A: {r}");
    let (r, err) = b.call(4, "save_state", json!({"name": "s", "file": "state.json"}));
    assert!(!err, "{r}");
    assert!(dir_b.join("state.json").exists());
    // Closing the session of A leaves the session of B.
    let (r, err) = a.call(5, "close", json!({}));
    assert!(!err, "{r}");
    let (r, err) = b.call(5, "eval", json!({"js": "document.title"}));
    assert!(!err && r.contains('B'), "{r}");
    // `sessions` names the sessions of the caller only.
    let (r, _) = b.call(6, "sessions", json!({}));
    assert_eq!(r.matches("main:").count(), 1, "{r}");
    let (r, _) = a.call(6, "sessions", json!({}));
    assert_eq!(r, "no live sessions");
    a.end();
    b.end();
    assert_eq!(std::env::current_dir().unwrap(), before, "the folder of the process did not change");
    let _ = std::fs::remove_dir_all(&root);
}
