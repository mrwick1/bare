#!/usr/bin/env python3
"""Resource use of one bare-mcp process: 1 and 8 headless sessions on a light and a heavy loopback page.

For each case it starts a fresh server with its own TMPDIR and BARE_DATA_DIR and records the cold start (spawn to the first open reply),
the steady PSS (/proc/PID/smaps_rollup), idle CPU over 10 s, threads, child processes, and the bytes in the temp dir and in the profile
dir. It records the same after it closes every session, and the `bare-mcp-*` folders left after the end of input.
Linux only. Usage: resource_bench.py BINARY [--runs 3]
"""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from loopback_mcp import pages

LIGHT = "<!doctype html><title>light</title><h1>Light</h1><p>One paragraph.</p><button>Go</button>"
ROWS = "".join(f"<tr><td>row {i}</td><td><a href='#r{i}'>link {i}</a></td><td>{'x' * 40}</td></tr>" for i in range(1500))
HEAVY = (
    "<!doctype html><title>heavy</title><style>td{padding:2px;border:1px solid #ccc}tr:nth-child(odd){background:#eee}</style>"
    f"<table>{ROWS}</table><div id=d></div>"
    "<script>const d=document.getElementById('d');for(let i=0;i<2000;i++){const e=document.createElement('p');e.textContent='n'+i;d.appendChild(e)}"
    "setInterval(()=>{},1000)</script>"
)


def read(path):
    try:
        return Path(path).read_text()
    except OSError:
        return ""


def pss_kib(pid):
    for line in read(f"/proc/{pid}/smaps_rollup").splitlines():
        if line.startswith("Pss:"):
            return int(line.split()[1])
    return 0


def threads(pid):
    for line in read(f"/proc/{pid}/status").splitlines():
        if line.startswith("Threads:"):
            return int(line.split()[1])
    return 0


def cpu_ticks(pid):
    f = read(f"/proc/{pid}/stat").rsplit(")", 1)[-1].split()
    return int(f[11]) + int(f[12])


def children(pid):
    count = 0
    for d in os.listdir("/proc"):
        if d.isdigit() and read(f"/proc/{d}/stat").rsplit(")", 1)[-1].split()[1:2] == [str(pid)]:
            count += 1
    return count


def tree_bytes(path):
    return sum(f.stat().st_size for f in Path(path).rglob("*") if f.is_file() and not f.is_symlink())


class Server:
    def __init__(self, binary, tmp, data):
        env = {"PATH": os.environ["PATH"], "HOME": str(data), "TMPDIR": str(tmp), "BARE_DATA_DIR": str(data), "BARE_SEED": "1"}
        self.proc = subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env)
        self.id = 0
        self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "bench", "version": "0"}})

    def rpc(self, method, params):
        self.id += 1
        self.proc.stdin.write((json.dumps({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}) + "\n").encode())
        self.proc.stdin.flush()
        reply = json.loads(self.proc.stdout.readline())
        assert reply.get("id") == self.id, reply
        return reply

    def tool(self, name, **args):
        reply = self.rpc("tools/call", {"name": name, "arguments": args})
        assert not reply["result"].get("isError"), reply
        return reply

    def stop(self):
        self.proc.stdin.close()
        self.proc.wait(timeout=30)


def snapshot(server, tmp, data, idle):
    pid = server.proc.pid
    time.sleep(1)
    row = {"pss_kib": pss_kib(pid), "threads": threads(pid), "children": children(pid), "tmp_bytes": tree_bytes(tmp), "profile_bytes": tree_bytes(data)}
    if idle:
        before = cpu_ticks(pid)
        time.sleep(10)
        row["idle_cpu_ms"] = (cpu_ticks(pid) - before) * 1000 // os.sysconf("SC_CLK_TCK")
    return row


def case(binary, url, sessions):
    with tempfile.TemporaryDirectory(prefix="bare-bench-") as base:
        tmp, data = Path(base, "tmp"), Path(base, "data")
        tmp.mkdir()
        data.mkdir()
        start = time.perf_counter()
        server = Server(binary, tmp, data)
        names = [f"s{i}" for i in range(sessions)]
        server.tool("open", url=url, session=names[0], profile=f"bench-{names[0]}")
        cold_ms = round((time.perf_counter() - start) * 1000)
        for n in names[1:]:
            server.tool("open", url=url, session=n, profile=f"bench-{n}")
        open_row = snapshot(server, tmp, data, True)
        for n in names:
            server.tool("close", session=n)
        closed_row = snapshot(server, tmp, data, True)
        server.stop()
        left = sorted(p.name for p in tmp.glob("bare-mcp-*"))
        return {"sessions": sessions, "cold_ms": cold_ms, "open": open_row, "closed": closed_row, "left_after_exit": left}


def cycles(binary, url):
    """8 open/close cycles in one process, then the end of input: the folders that stay."""
    with tempfile.TemporaryDirectory(prefix="bare-bench-") as base:
        tmp, data = Path(base, "tmp"), Path(base, "data")
        tmp.mkdir()
        data.mkdir()
        server = Server(binary, tmp, data)
        pid = server.proc.pid
        for i in range(8):
            server.tool("open", url=url, session=f"c{i}")
            server.tool("screenshot", session=f"c{i}")
            server.tool("close", session=f"c{i}")
        during = sorted(p.name for p in tmp.glob("bare-mcp-*"))
        time.sleep(1)
        pss = pss_kib(pid)
        server.stop()
        return {"folders_before_exit": len(during), "folders_after_exit": len(list(tmp.glob("bare-mcp-*"))), "pss_after_close_kib": pss}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--runs", type=int, default=3)
    a = ap.parse_args()
    binary = str(Path(a.binary).resolve(strict=True))
    out = {"binary": binary, "cases": [], "cycles": []}
    with pages({"/light": LIGHT, "/heavy": HEAVY}) as base:
        for name in ("light", "heavy"):
            for n in (1, 8):
                for _ in range(a.runs):
                    r = case(binary, f"{base}/{name}", n)
                    r["page"] = name
                    out["cases"].append(r)
        for _ in range(a.runs):
            out["cycles"].append(cycles(binary, f"{base}/light"))
    json.dump(out, sys.stdout, indent=1)


if __name__ == "__main__":
    main()
