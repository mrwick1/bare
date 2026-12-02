"""Loopback HTML server and pristine stdio MCP session for controlled probes."""

from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread

import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "agent-eval"))
from transcript import McpClient, Recorder


@contextmanager
def pages(routes):
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path not in routes:
                self.send_error(404)
                return
            body = routes[self.path].encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}"
        finally:
            server.shutdown()
            thread.join()


@contextmanager
def session(binary, env=None):
    binary = binary.resolve(strict=True)
    with TemporaryDirectory(prefix="bare-mcp-probe-") as folder:
        recorder = Recorder(Path(folder) / "transcript.jsonl")
        client = McpClient([str(binary)], recorder, env={
            "PATH": os.environ["PATH"], "HOME": folder, "BARE_DATA_DIR": "", "BARE_SEED": "1", **(env or {}),
        })

        def call(tool, **args):
            body, error = client.call(tool, timeout=10, **args)
            assert not error, f"{tool}: {body}"
            return body

        try:
            client.initialize()
            yield call
        finally:
            client.stop()
            recorder.close()
