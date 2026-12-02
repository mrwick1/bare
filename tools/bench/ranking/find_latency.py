#!/usr/bin/env python3
"""Time ranked find with the find-confidence model in shadow mode (default) and off (`BARE_FIND_MODEL=off`). Use a release binary.

    python3 tools/bench/ranking/find_latency.py target/release/bare-mcp [--finds 400] [--rounds 5] [--rows 40]

The two variants run in turn, one session each, so a drift of the machine hits both. It prints the p50 and p95 of one find call, in
milliseconds, and the difference. A call is the whole round trip through the MCP pipe, so the figure includes the noise of the pipe.
"""

import argparse
from html import escape
from pathlib import Path
import statistics
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from loopback_mcp import pages, session


def percentile(values, p):
    values = sorted(values)
    return values[min(len(values) - 1, int(len(values) * p))]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--finds", type=int, default=400)
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--rows", type=int, default=40)
    args = parser.parse_args()
    rows = "".join(f'<div role="group">{escape(a)} Atlas <button>Reserve</button></div>' for a in (f"Color{i}" for i in range(args.rows - 1)))
    body = "<!doctype html>" + rows + '<div role="group">Red Atlas <button>Reserve</button></div>'
    times = {"shadow": [], "off": []}
    with pages({"/": body}) as base:
        for _ in range(args.rounds):
            for name, env in (("shadow", None), ("off", {"BARE_FIND_MODEL": "off"})):
                with session(args.binary, env) as call:
                    call("open", url=base + "/")
                    for i in range(args.finds + 20):
                        start = time.perf_counter()
                        reply = call("find", role="button", query="Reserve Red Atlas")
                        elapsed = (time.perf_counter() - start) * 1000
                        if i >= 20:
                            times[name].append(elapsed)
                    assert "match_status" in reply
    for name, values in times.items():
        print(f"{name}: n={len(values)} p50={statistics.median(values):.3f} ms p95={percentile(values, 0.95):.3f} ms")
    print(f"added: p50={statistics.median(times['shadow']) - statistics.median(times['off']):+.3f} ms p95={percentile(times['shadow'], 0.95) - percentile(times['off'], 0.95):+.3f} ms")


if __name__ == "__main__":
    main()
