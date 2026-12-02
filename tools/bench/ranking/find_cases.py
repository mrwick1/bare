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


def evaluate(call, base, rows):
    scores = {arm: {"hits": 0, "absent_false_picks": 0} for arm in ("plain", "ranked")}
    for i, row in enumerate(rows):
        call("open", url=f"{base}/{i}")
        ids = {first_ref(call("find", css=f"#c{index}")): index
               for index in range(len(row["candidates"]))}
        for arm in scores:
            args = {"role": "button"}
            if arm == "ranked":
                args["query"] = row["query"]
            ref = first_ref(call("find", **args))
            pick = None if ref is None else ids[ref]
            scores[arm]["hits"] += pick == row["expected"]
            scores[arm]["absent_false_picks"] += row["expected"] is None and pick is not None
        call("close")
    return scores


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("fixtures", type=Path)
    args = parser.parse_args()
    rows = [json.loads(line) for line in args.fixtures.read_text().splitlines()]
    bodies = {}
    for i, row in enumerate(rows):
        bodies[f"/{i}"] = "<!doctype html>" + "".join(
            f'<div role="group">{escape(c["group"])} <button id="c{index}">{escape(c["name"])}</button></div>'
            for index, c in enumerate(row["candidates"])
        )
    with pages(bodies) as base, session(args.binary) as call:
        print(json.dumps({"cases": len(rows), "scores": evaluate(call, base, rows)}))


if __name__ == "__main__":
    main()
