#!/usr/bin/env python3
"""Measure one bare-mcp process running concurrent loopback journeys."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import math
import os
from pathlib import Path
import socket
import sys
import threading
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "agent-eval"))
import fixture
import tasks
from transcript import DeadlineError, McpClient, Recorder, Redactor, file_sha256


def summarize(journeys):
    tools = {}
    for journey in journeys:
        for call in journey["calls"]:
            tools.setdefault(call["tool"], []).append(call)
    successes = sum(not j["failures"] for j in journeys)
    result = {}
    for tool, calls in sorted(tools.items()):
        replies = sorted(c["ns"] for c in calls if c["status"] != "missing")
        result[tool] = {
            "calls": len(calls),
            "replies": len(replies),
            "failed": sum(c["status"] != "ok" for c in calls),
            "p95_ns": replies[math.ceil(0.95 * len(replies)) - 1] if replies else None,
        }
    return {
        "successes": successes,
        "journeys": len(journeys),
        "calls_per_success": sum(len(v) for v in tools.values()) / successes if successes else None,
        "tools": result,
    }


def run_session(client, session, server, count, barrier):
    task = tasks.TASKS["overlay_delayed"]
    journeys = []
    for index in range(count):
        server.reset(index + 1)
        ctx = tasks.Ctx(world=server.world, base=server.base, state={})
        calls = []
        failures = []
        barrier.wait()

        def timed_call(tool, **args):
            start = time.perf_counter_ns()
            status = "missing"
            try:
                body, error = client.call(tool, timeout=30, session=session, **args)
                status = "error" if error else "ok"
                if error:
                    failures.append(f"{tool}: {body}")
                return body, error
            finally:
                calls.append({"tool": tool, "ns": time.perf_counter_ns() - start, "status": status})

        def call(tool, **args):
            result = timed_call(tool, **args)
            if tool == "open" and not result[1]:
                text, error = timed_call("find", role="button", name="Accept cookies", exact=True)
                if not error and not text.startswith("1 match(es)"):
                    failures.append("overlay control not found")
            return result

        try:
            task.script(ctx, call)
        except DeadlineError as error:
            failures.append(str(error))
        ctx.state = server.state()
        failures.extend(c["name"] for c in task.grade(ctx) if not c["ok"])
        journeys.append({"session": session, "seed": index + 1, "calls": calls, "failures": failures})
    return journeys


def run(binary, path, sessions, count):
    path.mkdir()
    home = path / "home"
    home.mkdir()
    servers = [fixture.Fixture() for _ in range(sessions)]
    recorder = Recorder(path / "transcript.jsonl", Redactor(lambda: [s for f in servers for s in f.secrets()]))
    client = None
    load_before = os.getloadavg()
    try:
        client = McpClient([str(binary)], recorder, env={
            "PATH": os.environ["PATH"], "HOME": str(home), "BARE_DATA_DIR": "", "BARE_SEED": "1",
        })
        client.initialize()
        barrier = threading.Barrier(sessions, timeout=240)
        with ThreadPoolExecutor(max_workers=sessions) as pool:
            futures = [pool.submit(run_session, client, f"bench-{i}", server, count, barrier)
                       for i, server in enumerate(servers)]
            journeys = [row for future in futures for row in future.result()]
    finally:
        if client:
            client.stop()
        recorder.close()
        for server in servers:
            server.stop()
    return {
        **summarize(journeys), "sessions": sessions, "peak_rss_kib": client.hwm_kib,
        "exit_status": client.status, "load_before": load_before, "load_after": os.getloadavg(),
        "samples": journeys,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--browser-sha", required=True)
    parser.add_argument("--repetitions", type=int, default=3)
    parser.add_argument("--journeys-per-session", type=int, default=20)
    args = parser.parse_args()
    if args.repetitions < 3 or args.journeys_per_session < 1:
        parser.error("need at least three repetitions and one journey per session")
    binary = args.binary.resolve(strict=True)
    out = args.out.resolve()
    out.mkdir()
    results = {
        "browser_sha": args.browser_sha, "binary_sha256": file_sha256(binary),
        "host": socket.gethostname(), "logical_cpus": os.cpu_count(),
        "task": "overlay_delayed", "task_version": tasks.VERSION,
        "provider_tokens": None, "runs": [],
    }
    for rep in range(1, args.repetitions + 1):
        for n in (1, 4, 8):
            result = run(binary, out / f"{n}-{rep}", n, args.journeys_per_session)
            results["runs"].append({"repetition": rep, **result})
            print(json.dumps({"repetition": rep, **{k: v for k, v in result.items() if k != "samples"}}), flush=True)
    if file_sha256(binary) != results["binary_sha256"]:
        raise RuntimeError("benchmark binary changed during measurement")
    (out / "results.json").write_text(json.dumps(results, indent=2) + "\n")
    return int(any(r["successes"] != r["journeys"] or r["peak_rss_kib"] is None or r["exit_status"] != 0
                   for r in results["runs"]))


if __name__ == "__main__":
    sys.exit(main())
