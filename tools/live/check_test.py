"""Tests of check.mjs: real headless Chrome on a local page, and a stand-in for `bare-drive` that gives a part of the words."""
import http.server
import json
import os
import subprocess
import threading
from pathlib import Path

WORDS = [f"word{i}" for i in range(100)]
DRIVE = """#!/usr/bin/env python3
import json, sys
steps = open(sys.argv[-1]).read()
out = sys.argv[sys.argv.index("--out") + 1]
if "/broken" in steps:
    print('L3 wait js FAIL expect: no (the page stopped: Limit("x")) (idle)')
    sys.exit(1)
words = " ".join(f"word{i}" for i in range(50 if "/half" in steps else 100))
json.dump({"console": [{"level": "log", "text": f"LIVE{n}:{words[k:k + 400]}"} for n, k in enumerate(range(0, len(words), 400))]}, open(out + "/result.json", "w"))
"""


class Page(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        text = "bot wall" if self.path == "/wall" else " ".join(WORDS)
        self.send_response(200)
        self.send_header("content-type", "text/html")
        self.end_headers()
        self.wfile.write(f"<body><p>{text}</p></body>".encode())

    def log_message(self, *args):
        pass


def test_each_status_and_the_sites_that_got_worse(tmp_path):
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Page)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    drive = tmp_path / "drive"
    drive.write_text(DRIVE)
    drive.chmod(0o755)
    names = ["full", "half", "broken", "wall"]
    sites = tmp_path / "sites.txt"
    sites.write_text("# a comment\n" + "".join(f"{n} http://127.0.0.1:{server.server_port}/{n}\n" for n in names))
    out = tmp_path / "out"
    last = out / "2026-01-01T0000"
    last.mkdir(parents=True)
    (last / "result.json").write_text(json.dumps([{"name": n, "status": "ok"} for n in ("full", "half")]))
    script = Path(__file__).with_name("check.mjs")
    subprocess.run([script, "--sites", sites, "--out", out, "--jobs", "4"], check=True, env={**os.environ, "BARE_DRIVE": str(drive)}, timeout=60)
    server.shutdown()
    run = max(d for d in out.iterdir() if d != last)
    rows = {r["name"]: r for r in json.loads((run / "result.json").read_text())}
    assert {n: (r["status"], r["share"]) for n, r in rows.items()} == {"full": ("ok", 100), "half": ("less", 50), "broken": ("fail", 0), "wall": ("skip", 0)}
    assert rows["broken"]["error"] == 'exit 1: Limit("x")'
    assert "Worse than the last run: half." in (run / "report.md").read_text()
    assert (run / "full.chrome.png").exists()
