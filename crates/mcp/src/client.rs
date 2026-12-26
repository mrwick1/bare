//! One client of the server: the loop that reads its requests, routes them, and writes the replies. It works over any reader and
//! writer. A stdio server serves one client over stdin and stdout; the host (`--host`) serves each connection of its socket as one client.
use crate::host::Host;
use crate::{Input, Out, Shared, scratch};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

/// What one client brings. `Default` is a stdio client with no setting.
#[derive(Default)]
pub(crate) struct ClientOpts {
    /// Empty for a stdio server. `<n>-` for client n of a host: it is in the name of the temp folders of this client.
    pub tag: String,
    /// The working folder of the agent (Linux, host only). Relative paths of this client start here.
    pub cwd: Option<PathBuf>,
    /// `tools/list` shows every tool from the start (`BARE_MCP_TOOLS=all` of this client).
    pub all_tools: bool,
    /// `BARE_MCP_SNAPSHOT_MODE=all` of this client.
    pub snapshot_all: bool,
    /// Each reply line starts with the request id and a tab (empty for a notification): the host protocol.
    pub framed: bool,
    /// `WAYLAND_DISPLAY` of the agent (host only): a window opens on the display of the host, so another display is refused.
    pub wayland: Option<String>,
    /// Why this stdio server runs in its own process although `BARE_MCP_HOST=1` asked for the host: the `open` receipt says it.
    pub host_note: Option<String>,
    /// Sessions of this agent that ended with a host that died (host only).
    pub lost: Vec<String>,
}

impl ClientOpts {
    /// The settings of a stdio server: its own environment.
    pub fn from_env() -> Self {
        ClientOpts {
            all_tools: std::env::var_os("BARE_MCP_TOOLS").is_some_and(|v| v == "all"),
            snapshot_all: std::env::var("BARE_MCP_SNAPSHOT_MODE").is_ok_and(|v| v == "all"),
            ..Default::default()
        }
    }
}

/// Serve one client until its input ends or its output fails. It cancels its calls, closes its pages and removes its temp folders. The
/// profiles that other clients use stay open.
pub(crate) fn serve<R, W>(host: Arc<Host>, input: R, output: W, opts: ClientOpts)
where
    R: BufRead + Send + 'static,
    W: Write + Send + 'static,
{
    // This thread only reads requests and routes them (`Shared::handle_line`), so `ping`, `tools/list` and `notifications/cancelled` are
    // answered while pages work. A thread writes the replies, one whole line at a time. Each live session has a thread of its own that runs
    // its calls in order and its page between calls (#471): timers, replies and the requests that they start, as in a browser tab. A page
    // with work due now runs again after 1 ms at the earliest, so it does not spin a core.
    let (otx, orx) = mpsc::channel::<Out>();
    let (itx, irx) = mpsc::channel::<Input>();
    let gone = itx.clone();
    let shared = Arc::new(Shared::new(host, otx, &opts));
    shared.enter_folder();
    let framed = opts.framed;
    let mut output = output;
    std::thread::spawn(move || {
        for m in orx {
            match m {
                Out::Line { id, text } => {
                    let wrote = if framed { writeln!(output, "{id}\t{text}") } else { writeln!(output, "{text}") };
                    if wrote.and_then(|_| output.flush()).is_err() {
                        let _ = gone.send(Input::WriterGone);
                        return;
                    }
                }
                Out::Flush(ack) => {
                    let _ = ack.send(());
                }
            }
        }
    });
    std::thread::spawn(move || {
        for line in input.lines() {
            match line {
                Ok(l) => {
                    if itx.send(Input::Line(l)).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = itx.send(Input::Eof);
    });
    while let Ok(Input::Line(line)) = irx.recv() {
        shared.handle_line(&line);
    }
    shared.shutdown();
    if opts.tag.is_empty() {
        scratch::remove_own();
    } else {
        scratch::remove_client(&opts.tag);
    }
}
