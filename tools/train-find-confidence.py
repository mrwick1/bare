#!/usr/bin/env python3
"""Train and check the find-confidence model of Bare: L2 logistic regression on the nine binned find features. Python stdlib only.

The model decides one thing: is the top match of a unique winner the right one? A case with no name match (`insufficient_evidence`) or a
tie (`ambiguous`) stays with the rule. Inputs are the fixtures of `tools/bench/ranking/hard_cases.py`, the `--features-out` file of
`tools/bench/ranking/find_cases.py` (it holds the bins of the build) and `tools/bench/ranking/hard-split.json`.

    fit     Train on the development families only. Write the weights (JSON) and, with --rust-out, the Rust const.
    eval    Count errors and recall of the rule and of the model on one split. Run it on `held_out` once, after `fit`.
    parity  Compare the verdicts that the Rust build logged (`shadow`) with the verdicts of this script. No accuracy is printed.

    python3 tools/train-find-confidence.py fit HARD FEATURES SPLIT --out W.json --rust-out crates/drive/src/findmodel_weights.rs
    python3 tools/train-find-confidence.py eval HARD FEATURES SPLIT W.json --set held_out
    python3 tools/train-find-confidence.py parity HARD FEATURES SPLIT W.json
"""

import argparse
import json
import math
from pathlib import Path
import random
import struct

JOB, SCHEMA, RANKER = "find-confidence", 1, 1
FEATURES = ["role_overlap", "name_overlap", "context_overlap", "margin", "tied_best", "candidates", "coverage", "exact_name", "extra_words"]
# Sign constraints (FINAL-model.md): margin and exact name >= 0, tied-best count <= 0.
NONNEGATIVE, NONPOSITIVE = (3, 7), (4,)


def f32(x):
    return struct.unpack("f", struct.pack("f", x))[0]


def f32_text(x):
    """The shortest decimal text that reads back as the same f32."""
    for digits in range(1, 10):
        text = f"{x:.{digits}g}"
        if f32(float(text)) == x:
            return text if any(c in text for c in ".e") else text + ".0"
    raise ValueError(x)


def load(fixtures, features, split_path):
    """Rows of (fixture, result, part), part being "dev" or "held_out". The split must not overlap."""
    split = json.loads(Path(split_path).read_text())
    overlap = set(split["dev"]) & set(split["held_out"])
    if overlap:
        raise ValueError(f"families in both dev and held_out: {sorted(overlap)}")
    part = {name: key for key in ("dev", "held_out") for name in split[key]}
    rows = [json.loads(line) for line in Path(fixtures).read_text().splitlines() if line.strip()]
    got = [json.loads(line) for line in Path(features).read_text().splitlines() if line.strip()]
    if len(rows) != len(got) or any(g["case"] != i for i, g in enumerate(got)):
        raise ValueError("the features file is not for these fixtures")
    unknown = {r["site"] for r in rows} - set(part)
    if unknown:
        raise ValueError(f"families not in the split: {sorted(unknown)}")
    return [(r, g, part[r["site"]]) for r, g in zip(rows, got)]


def right(row, got):
    return row["expected"] is not None and got["pick"] == row["expected"]


def unique_winner(got):
    """The model applies here. No name match and a tie stay with the rule."""
    return got["status"] != "insufficient_evidence" and got["features"]["tied_best"] == 1


def score(weights, bias, bins):
    """The score as the Rust build computes it: f32 products and sums, in order."""
    z = bias
    for w, b in zip(weights, bins):
        z = f32(z + f32(w * b))
    return z


def verdict(model, got):
    if got["status"] == "insufficient_evidence":
        return "insufficient_evidence"
    if not unique_winner(got):
        return "ambiguous"
    return "supported" if score(model["weights"], model["bias"], got["features"]["bins"]) >= model["threshold"] else "ambiguous"


def fit_weights(data, seed, l2, steps=3000, rate=0.1):
    """Full-batch gradient descent on the mean log loss plus l2/2 * |w|^2 (the bias is free), with the sign constraints projected."""
    rng = random.Random(seed)
    w = [rng.gauss(0, 0.01) for _ in FEATURES]
    b = 0.0
    n = len(data)
    for _ in range(steps):
        gw, gb = [l2 * x for x in w], 0.0
        for bins, y in data:
            z = b + sum(wi * xi for wi, xi in zip(w, bins))
            e = 1 / (1 + math.exp(-z)) - y
            gb += e / n
            for i, xi in enumerate(bins):
                gw[i] += e * xi / n
        w = [wi - rate * g for wi, g in zip(w, gw)]
        b -= rate * gb
        for i in NONNEGATIVE:
            w[i] = max(w[i], 0.0)
        for i in NONPOSITIVE:
            w[i] = min(w[i], 0.0)
    return w, b


def pick_threshold(scored, total_right, min_recall):
    """scored: (score, correct) of the unique winners of dev. The threshold is the middle of a gap between two scores. Among the ones
    that keep recall of correct winners at `min_recall` or more, take the fewest errors, then the most correct winners."""
    values = sorted({s for s, _ in scored})
    cuts = [values[0] - 1.0] + [(a + b) / 2 for a, b in zip(values, values[1:])] + [values[-1] + 1.0]
    best = None
    for t in cuts:
        correct = sum(1 for s, ok in scored if s >= t and ok)
        errors = sum(1 for s, ok in scored if s >= t and not ok)
        if total_right and correct / total_right >= min_recall and (best is None or (errors, -correct) < best[0]):
            best = ((errors, -correct), t)
    if best is None:
        raise ValueError("no threshold keeps the recall")
    return best[1]


def fit(rows, seed=1, l2=0.01, min_recall=0.95):
    # Only development rows are read. A held-out row is dropped here and never used again.
    dev = [(r, g) for r, g, part in rows if part == "dev"]
    shared = {r["site"] for r, _ in dev} & {r["site"] for r, _, part in rows if part == "held_out"}
    if shared:
        raise ValueError(f"training and held-out families overlap: {sorted(shared)}")
    data = [(g["features"]["bins"], float(right(r, g))) for r, g in dev if unique_winner(g)]
    if not data:
        raise ValueError("no unique winner in the development rows")
    w, b = fit_weights(data, seed, l2)
    w, b = [f32(x) for x in w], f32(b)
    scored = [(score(w, b, bins), bool(y)) for bins, y in data]
    threshold = f32(pick_threshold(scored, sum(right(r, g) for r, g in dev), min_recall))
    return {
        "job": JOB, "schema_version": SCHEMA, "ranker_version": RANKER, "features": FEATURES, "seed": seed, "l2": l2, "min_recall": min_recall,
        "weights": w, "bias": b, "threshold": threshold,
        "trained_on": {"families": sorted({r["site"] for r, _ in dev}), "cases": len(dev), "unique_winners": len(data)},
    }


def rust_text(model):
    return (
        "// Written by tools/train-find-confidence.py. Do not edit.\n"
        f"pub const MODEL: Model = Model {{ job: {json.dumps(model['job'])}, schema: {model['schema_version']}, ranker: {model['ranker_version']},\n"
        f"    weights: [{', '.join(f32_text(w) for w in model['weights'])}],\n"
        f"    bias: {f32_text(model['bias'])}, threshold: {f32_text(model['threshold'])} }};\n"
    )


def tally(rows, status):
    """rows: (fixture, result); status: the status of each. Same columns as find_rule_report.py."""
    t = dict.fromkeys(("cases", "present", "right", "correct", "errors", "ambiguous", "insufficient"), 0)
    for (row, got), st in zip(rows, status):
        ok = right(row, got)
        t["cases"] += 1
        t["present"] += row["expected"] is not None
        t["right"] += ok
        t["correct"] += st == "supported" and ok
        t["errors"] += st == "supported" and not ok
        t["ambiguous"] += st == "ambiguous"
        t["insufficient"] += st == "insufficient_evidence"
    return t


def line(name, t):
    recall = f"{t['correct'] / t['right']:.1%}" if t["right"] else "n/a"
    return f"| {name} | {t['cases']} | {t['right']} | {t['errors']} | {t['correct']} | {recall} | {t['ambiguous']} | {t['insufficient']} |"


def evaluate(rows, model, part):
    scope = [(r, g) for r, g, p in rows if part in ("all", p)]
    out = ["| variant | cases | top-1 right | errors | correct `supported` | recall | `ambiguous` | `insufficient_evidence` |", "|---|---:|---:|---:|---:|---:|---:|---:|"]
    out.append(line("rule", tally(scope, [g["status"] for _, g in scope])))
    out.append(line("model", tally(scope, [verdict(model, g) for _, g in scope])))
    close = [(r, g) for r, g in scope if r.get("kind") == "close"]
    if close:
        out.append("")
        out.append(f"close cases ({len(close)}): `ambiguous` rule {sum(g['status'] == 'ambiguous' for _, g in close)}, model {sum(verdict(model, g) == 'ambiguous' for _, g in close)}")
    return "\n".join(out)


def parity(rows, model):
    """Count the cases where the build's shadow verdict and this script's verdict differ."""
    bad = [(i, g["shadow"], verdict(model, g)) for i, (_, g, _) in enumerate(rows) if g["shadow"] is None or g["shadow"]["model"] != verdict(model, g)]
    scores = [abs(g["shadow"]["score"] - score(model["weights"], model["bias"], g["features"]["bins"])) for _, g, _ in rows if g["shadow"]]
    return len(rows), bad, max(scores, default=0.0)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("fit", "eval", "parity"):
        p = sub.add_parser(name)
        p.add_argument("fixtures")
        p.add_argument("features")
        p.add_argument("split")
        if name == "fit":
            p.add_argument("--out", required=True)
            p.add_argument("--rust-out")
            p.add_argument("--seed", type=int, default=1)
            p.add_argument("--l2", type=float, default=0.01)
            p.add_argument("--min-recall", type=float, default=0.95)
        else:
            p.add_argument("weights")
        if name == "eval":
            p.add_argument("--set", choices=("dev", "held_out", "all"), required=True)
    args = ap.parse_args()
    rows = load(args.fixtures, args.features, args.split)
    if args.cmd == "fit":
        model = fit(rows, args.seed, args.l2, args.min_recall)
        Path(args.out).write_text(json.dumps(model, indent=1) + "\n")
        if args.rust_out:
            Path(args.rust_out).write_text(rust_text(model))
        print(json.dumps({k: model[k] for k in ("weights", "bias", "threshold", "trained_on")}))
        return
    model = json.loads(Path(args.weights).read_text())
    if (model["job"], model["schema_version"], model["ranker_version"]) != (JOB, SCHEMA, RANKER):
        raise SystemExit("the weights are not for this trainer version")
    if args.cmd == "eval":
        print(evaluate(rows, model, args.set))
    else:
        n, bad, worst = parity(rows, model)
        print(f"{n} cases, {len(bad)} verdicts differ, largest score difference {worst:.2e}")
        raise SystemExit(1 if bad else 0)


if __name__ == "__main__":
    main()
