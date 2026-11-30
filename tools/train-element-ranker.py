#!/usr/bin/env python3
"""Train and evaluate Bare's local linear element ranker."""
import argparse
import json
import math
from pathlib import Path
import shlex
import subprocess
import time

BASELINE = [1.0, 2.0, 3.0]


def records(path):
    with path.open(encoding="utf-8") as source:
        return [json.loads(line) for line in source if line.strip()]


def vector(values):
    if len(values) != len(BASELINE) or any(
        not isinstance(value, (int, float)) or not 0 <= value <= 1 for value in values
    ):
        raise ValueError("expected three numeric features between 0 and 1")
    return values


def score(weights, features):
    return sum(weight * value for weight, value in zip(weights, features))


def train(feedback):
    differences = [
        [a - b for a, b in zip(vector(row["selected"]), vector(row["rejected"]))]
        for row in feedback if row["rejected"] is not None
    ]
    if not differences:
        raise ValueError("training needs at least one verified correction")
    weights = BASELINE.copy()
    for _ in range(40):
        for diff in differences:
            margin = max(-50, min(50, score(weights, diff)))
            step = 0.1 / (1 + math.exp(margin))
            weights = [max(-100, min(100, w + step * d)) for w, d in zip(weights, diff)]
    return weights


def evaluate(fixtures, weights, command):
    hits = {"exact_order": 0, "default_weights": 0, "trained_weights": 0}
    if command:
        hits["local_llm"] = 0
    latency_ms = []
    for row in fixtures:
        candidates = row["candidates"]
        features = [vector(candidate["features"]) for candidate in candidates]
        expected = row["expected"]
        if type(expected) is not int or not 0 <= expected < len(candidates):
            raise ValueError("expected candidate index is out of range")
        hits["exact_order"] += expected == 0
        for key, model in [("default_weights", BASELINE), ("trained_weights", weights)]:
            hits[key] += expected == max(range(len(features)), key=lambda i: score(model, features[i]))
        if command:
            prompt = {"query": row["query"], "candidates": [c["text"] for c in candidates]}
            start = time.monotonic()
            try:
                result = subprocess.run(
                    command, input=json.dumps(prompt), text=True,
                    capture_output=True, check=True, timeout=30,
                )
                prediction = json.loads(result.stdout)
                hits["local_llm"] += type(prediction) is int and prediction == expected
            except (subprocess.SubprocessError, ValueError):
                pass
            latency_ms.append(round((time.monotonic() - start) * 1000))
    return {"cases": len(fixtures), "top1_hits": hits, "local_llm_latency_ms": latency_ms}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("feedback", type=Path)
    parser.add_argument("held_out", type=Path, help="curated JSONL fixtures from separate sites")
    parser.add_argument("output", type=Path, help="new weights file; must not already exist")
    parser.add_argument("--llm-command", help="local executable and arguments for offline evaluation")
    args = parser.parse_args()
    try:
        weights = train(records(args.feedback))
        fixtures = records(args.held_out)
        if not fixtures:
            raise ValueError("held-out evaluation needs at least one fixture")
        metrics = evaluate(fixtures, weights, shlex.split(args.llm_command) if args.llm_command else None)
        with args.output.open("x", encoding="utf-8") as output:
            json.dump(weights, output)
            output.write("\n")
        print(json.dumps(metrics))
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
