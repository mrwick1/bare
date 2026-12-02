#!/usr/bin/env python3
"""Count the errors of the find rule: tables of markdown from the fixtures and the `--cases-out` file of find_cases.py.

    python3 tools/bench/ranking/find_rule_report.py FIXTURES.jsonl CASES.jsonl [--split tools/bench/ranking/hard-split.json]
"""

import argparse
from collections import defaultdict
import json
from pathlib import Path

HEAD = "| {} | cases | present | top-1 right | correct `supported` | rule errors | `ambiguous` | `insufficient_evidence` | recall |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|"


def tally(pairs):
    """pairs: (fixture row, result row). Rule errors are `supported` with a pick that is not the target, or with no target."""
    t = defaultdict(int)
    for row, got in pairs:
        right = row["expected"] is not None and got["pick"] == row["expected"]
        t["cases"] += 1
        t["present"] += row["expected"] is not None
        t["right"] += right
        t["correct"] += got["status"] == "supported" and right
        t["errors"] += got["status"] == "supported" and not right
        t["ambiguous"] += got["status"] == "ambiguous"
        t["insufficient"] += got["status"] == "insufficient_evidence"
    return t


def line(name, t):
    recall = f"{t['correct'] / t['right']:.0%}" if t["right"] else "n/a"
    return f"| {name} | {t['cases']} | {t['present']} | {t['right']} | {t['correct']} | {t['errors']} | {t['ambiguous']} | {t['insufficient']} | {recall} |"


def table(label, groups):
    return "\n".join([HEAD.format(label), *(line(n, tally(p)) for n, p in groups)])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixtures", type=Path)
    parser.add_argument("cases", type=Path)
    parser.add_argument("--split", type=Path)
    args = parser.parse_args()
    rows = [json.loads(line) for line in args.fixtures.read_text().splitlines()]
    got = [json.loads(line) for line in args.cases.read_text().splitlines()]
    assert len(rows) == len(got) and all(g["case"] == i for i, g in enumerate(got)), "the cases file is not for these fixtures"
    pairs = list(zip(rows, got))
    by = lambda key: sorted({r[key] for r in rows if r.get(key)})
    if args.split:
        split = json.loads(args.split.read_text())
        part = {n: ("held_out" if n in split["held_out"] else "dev") for n in split["held_out"] + split["dev"]}
        print(table("split", [("all", pairs), ("dev", [p for p in pairs if part[p[0]["site"]] == "dev"]), ("held out", [p for p in pairs if part[p[0]["site"]] == "held_out"])]))
        for name in ("dev", "held_out"):
            print()
            print(table(f"{name} family", [(s, [p for p in pairs if p[0]["site"] == s]) for s in split[name]]))
    else:
        print(table("all", [("all", pairs)]))
    if by("kind"):
        print()
        print(table("kind", [(k, [p for p in pairs if p[0].get("kind") == k]) for k in by("kind")]))


if __name__ == "__main__":
    main()
