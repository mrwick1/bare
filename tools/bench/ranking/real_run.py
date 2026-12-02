#!/usr/bin/env python3
"""Run ranked find on the frozen real pages and record the rule verdict, the shadow-model verdict and the feature vector of each case.

    python3 tools/bench/ranking/real_run.py BARE_MCP PAGES_DIR CASES.jsonl OUT.jsonl [--split held_out] [--max-order N] [--jobs 8] [--page-host 10.0.2.2] [--dump]

Pages come from a loopback server (the frozen files hold no script and no external reference). For a build in the Windows VM, BARE_MCP is a script that
runs it over ssh and `--page-host 10.0.2.2` is how the VM reaches the host's loopback. `BARE_FIND_DEBUG=1` adds the features and the
`shadow` verdict to the reply. The oracle ref of a present case comes from an unranked `find css=[data-fr="N"]`; a case whose target
has no match there is `unreachable` and the scorer leaves it out. `--dump` (local builds only) adds `all`: every candidate of the ranked find
from `BARE_FIND_DUMP` (mark, role, name, context, place, flags, features, score, box), for the ranker lab. Output has one row per case, sorted by id. It holds no ref: refs count per session, so they change between runs.
"""

import argparse
from collections import defaultdict
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from multiprocessing import Pool
from pathlib import Path
import re
import sys
from threading import Thread

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from loopback_mcp import session

LINE = re.compile(r'^\[(e\d+)\] (\S+)(?: "((?:[^"\\]|\\.)*)")?', re.M)


def serve(pages_dir):
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            path = pages_dir / (self.path.lstrip("/") + ".html")
            if not path.is_file() or "/" in self.path.lstrip("/"):
                self.send_error(404)
                return
            body = path.read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    Thread(target=server.serve_forever, daemon=True).start()
    return server


def run_case(call, case, dump=None):
    out = {"id": case["id"]}
    oracle = None
    if case["expected"] is not None:
        try:
            m = LINE.search(call("find", css=case["expected"]))
        except AssertionError:
            m = None
        if not m:
            out["unreachable"] = True
            return out
        oracle = m[1]
        out["oracle_role"], out["oracle_name"] = m[2], m[3]
    if dump:
        dump.write_text("")
    reply = call("find", query=case["query"])
    if dump:
        lines = dump.read_text().splitlines()
        out["all"] = json.loads(lines[-1])["candidates"] if lines else []
    status = re.search(r"match_status=(\w+)", reply)
    top = LINE.search(reply)
    debug = re.search(r'\{"(?:candidates|features)".*\}$', reply, re.S)
    info = json.loads(debug[0]) if debug else {}
    out.update(status=status and status[1], pick_role=top and top[2], pick_name=top and top[3],
               right=oracle is not None and top is not None and top[1] == oracle, features=info.get("features"), shadow=info.get("shadow"),
               top_score=info.get("top_score"), candidates=(info.get("features") or {}).get("candidates"))
    return out


def work(job):
    binary, pages_dir, groups, page_host, dump = job
    server = serve(pages_dir)
    base = f"http://{page_host}:{server.server_port}"
    results = []
    stack = None
    try:
        for page, cases in groups:
            for attempt in range(2):
                if stack is None:
                    stack = session(Path(binary), {"BARE_FIND_DEBUG": "1", **({"BARE_FIND_DUMP": str(dump)} if dump else {})})
                    call = stack.__enter__()
                try:
                    call("open", url=f"{base}/{page}")
                    got = [run_case(call, c, dump) for c in cases]
                    call("close")
                    results += got
                    break
                except Exception as e:  # a hung or dead session: start a new one, once
                    try:
                        stack.__exit__(None, None, None)
                    except Exception:
                        pass
                    stack = None
                    if attempt:
                        results += [{"id": c["id"], "error": str(e)[:200]} for c in cases]
    finally:
        if stack is not None:
            stack.__exit__(None, None, None)
        server.shutdown()
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("pages", type=Path)
    parser.add_argument("cases", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--split", choices=("dev", "held_out"))
    parser.add_argument("--max-order", type=int)
    parser.add_argument("--jobs", type=int, default=8)
    parser.add_argument("--page-host", default="127.0.0.1")
    parser.add_argument("--sites", help="comma list: only these sites")
    parser.add_argument("--dump", action="store_true", help="record every candidate (local builds only)")
    args = parser.parse_args()
    cases = [json.loads(line) for line in args.cases.read_text().splitlines()]
    cases = [c for c in cases if (not args.split or c["split"] == args.split) and (args.max_order is None or c["order"] < args.max_order)
             and (not args.sites or c["site"] in args.sites.split(","))]
    by_page = defaultdict(list)
    for c in cases:
        by_page[c["page"]].append(c)
    groups = sorted(by_page.items())
    dumps = [args.out.with_name(f"{args.out.name}.dump{i}") if args.dump else None for i in range(args.jobs)]
    jobs = [(str(args.binary), args.pages, groups[i::args.jobs], args.page_host, dumps[i]) for i in range(args.jobs)]
    with Pool(args.jobs) as pool:
        rows = [r for part in pool.map(work, jobs) for r in part]
    rows.sort(key=lambda r: r["id"])
    for d in filter(None, dumps):
        d.unlink(missing_ok=True)
    args.out.write_text("".join(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n" for r in rows))
    print(f"{len(rows)} cases run, {sum('error' in r for r in rows)} errors, {sum(bool(r.get('unreachable')) for r in rows)} unreachable")


if __name__ == "__main__":
    main()
