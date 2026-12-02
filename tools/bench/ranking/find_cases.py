#!/usr/bin/env python3
"""Compare actual plain and ranked MCP find against the offline fixture labels."""

import argparse
from html import escape
import json
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from loopback_mcp import pages, session


def first_ref(text):
    match = re.search(r"\[(e\d+)\]", text)
    return match[1] if match else None


def evaluate(call, base, rows, detail=None):
    scores = {arm: {"hits": 0, "absent_false_picks": 0} for arm in ("plain", "ranked")}
    scores["ranked"].update(supported=0, absent_supported=0, present_supported=0)
    for i, row in enumerate(rows):
        call("open", url=f"{base}/{i}")
        ids = {first_ref(call("find", css=f"#c{index}")): index
               for index in range(len(row["candidates"]))}
        for arm in scores:
            args = {"role": "button"}
            if arm == "ranked":
                args["query"] = row["query"]
            reply = call("find", **args)
            ref = first_ref(reply)
            pick = None if ref is None else ids[ref]
            if arm == "ranked":
                status = re.search(r"match_status=(\w+)", reply)
                supported = bool(status) and status[1] == "supported"
                scores[arm]["supported"] += supported
                scores[arm]["absent_supported"] += supported and row["expected"] is None
                scores[arm]["present_supported"] += supported and row["expected"] is not None
                if detail is not None:
                    debug = re.search(r'\{"(?:candidates|features)".*\}$', reply, re.DOTALL)
                    detail.append({"case": i, "site": row.get("site"), "kind": row.get("kind"), "expected": row["expected"], "pick": pick,
                                   "status": status and status[1], "features": json.loads(debug[0])["features"] if debug else None,
                                   "shadow": json.loads(debug[0]).get("shadow") if debug else None})
            scores[arm]["hits"] += pick == row["expected"]
            scores[arm]["absent_false_picks"] += row["expected"] is None and pick is not None
        call("close")
    return scores


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("fixtures", type=Path)
    parser.add_argument("--features-out", type=Path, help="run with BARE_FIND_DEBUG and write the feature vector of each ranked case here")
    parser.add_argument("--cases-out", type=Path, help="write the status and pick of each ranked case here")
    args = parser.parse_args()
    rows = [json.loads(line) for line in args.fixtures.read_text().splitlines()]
    bodies = {}
    for i, row in enumerate(rows):
        bodies[f"/{i}"] = "<!doctype html>" + "".join(
            f'<div role="group">{escape(c["group"])} <button id="c{index}">{escape(c["name"])}</button></div>'
            for index, c in enumerate(row["candidates"])
        )
    detail = [] if args.features_out or args.cases_out else None
    with pages(bodies) as base, session(args.binary, {"BARE_FIND_DEBUG": "1"} if args.features_out else None) as call:
        print(json.dumps({"cases": len(rows), "scores": evaluate(call, base, rows, detail)}))
    for path in (args.features_out, args.cases_out):
        if path:
            path.write_text("".join(json.dumps(d) + "\n" for d in detail))


if __name__ == "__main__":
    main()
