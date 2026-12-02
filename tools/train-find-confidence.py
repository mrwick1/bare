#!/usr/bin/env python3
"""Train and check the find-confidence model of Bare on real pages. Python stdlib only.

The model decides one thing: is the top match of a unique winner the right one? No name match (`insufficient_evidence`) and a tie
(`ambiguous`) stay with the rule. It is a logistic regression on the nine find features, each one cut into bins by EDGES. Each bin has
one weight, so a feature need not be a straight line. The weights are whole numbers in units of 1/SCALE, so the score is exact in
Python and in Rust. The threshold is folded into the bias: a unique winner is `supported` when the score is 0 or more.

Inputs are `tools/bench/ranking/real-cases.jsonl` (it holds the split of each case) and the output of `real_run.py` for a Bare build
(`BARE_FIND_DEBUG=1`: the raw features and the bins of the build). Only `dev` cases are read by `fit`. Everything chosen here (weights,
threshold) comes from cross-validation by site inside dev.

    fit     Train on dev. Print the dev cross-validation table. Write the weights (JSON) and, with --rust-out, the Rust const.
    parity  Compare the bins and the shadow verdicts that the Rust build logged with the ones of this script. Prints no accuracy.

    python3 tools/train-find-confidence.py fit CASES RUN --out W.json --rust-out crates/drive/src/findmodel_weights.rs
    python3 tools/train-find-confidence.py parity CASES RUN W.json [--split dev]
"""

import argparse
from collections import Counter
import hashlib
import json
import math
from pathlib import Path

JOB, SCHEMA, RANKER, SCALE = "find-confidence", 2, 1, 16
KEYS = ["role_overlap", "name_overlap", "context_overlap", "margin", "tied_best", "candidates", "coverage", "exact_name", "extra_words"]
OVERLAP = [1e-9, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0 - 1e-9]
# Must equal `BIN_EDGES` of crates/drive/src/ranktext.rs; `parity` checks it on every case. A value is in bin n when n edges are at or
# below it. `tied_best` is always 1 for a unique winner and `candidates` is the same for all candidates of a page: both have one bin.
EDGES = [OVERLAP, OVERLAP, OVERLAP, [0.5, 1.0, 2.0], [], [], [0.3, 0.5, 0.6, 0.75, 0.9, 1.0 - 1e-9], [1.0], [1.0, 2.0, 3.0, 4.0, 6.0, 9.0, 14.0, 22.0, 40.0]]
OFFSETS = [sum(len(e) + 1 for e in EDGES[:i]) for i in range(len(EDGES))]
TOTAL = sum(len(e) + 1 for e in EDGES)
FOLDS, FOLD_SALT = 5, "cv1"


def active(features):
    """The weight index of each feature: its offset plus its bin."""
    return tuple(o + sum(1 for e in edges if float(features[k]) >= e) for o, edges, k in zip(OFFSETS, EDGES, KEYS))


def load(cases_path, run_path):
    """(case, result) of the runs that scored: no error, a status, and a target that Bare listed (as `real_score.py`)."""
    cases = {c["id"]: c for c in map(json.loads, Path(cases_path).read_text().splitlines())}
    out = []
    for line in Path(run_path).read_text().splitlines():
        r = json.loads(line)
        if "error" in r or r.get("unreachable") or r.get("status") is None:
            continue
        out.append((cases[r["id"]], r))
    return out


def unique_winner(r):
    """The model applies here. No name match and a tie stay with the rule."""
    return r["status"] != "insufficient_evidence" and r["features"]["tied_best"] == 1


def score(model, idx):
    return model["bias"] + sum(model["weights"][i] for i in idx)


def verdict(model, r):
    if r["status"] == "insufficient_evidence":
        return "insufficient_evidence"
    if not unique_winner(r):
        return "ambiguous"
    return "supported" if score(model, active(r["features"])) >= 0 else "ambiguous"


def fit_weights(data, l2, steps):
    """Adam on the mean log loss plus l2/2 * |w|^2 (the bias is free). `data`: (indices, right) of unique winners. Zero start: no randomness."""
    counts = Counter(data)
    items = [(idx, y, n) for (idx, y), n in sorted(counts.items())]
    total = len(data)
    w, b = [0.0] * TOTAL, 0.0
    m, v = [0.0] * (TOTAL + 1), [0.0] * (TOTAL + 1)
    for t in range(1, steps + 1):
        g = [l2 * x for x in w] + [0.0]
        for idx, y, n in items:
            e = (1 / (1 + math.exp(-(b + sum(w[i] for i in idx)))) - y) * n / total
            for i in idx:
                g[i] += e
            g[TOTAL] += e
        for i in range(TOTAL + 1):
            m[i] = 0.9 * m[i] + 0.1 * g[i]
            v[i] = 0.999 * v[i] + 0.001 * g[i] * g[i]
            step = 0.05 * (m[i] / (1 - 0.9**t)) / (math.sqrt(v[i] / (1 - 0.999**t)) + 1e-8)
            if i < TOTAL:
                w[i] -= step
            else:
                b -= step
    return w, b


def quantize(w, b):
    q = [round(x * SCALE) for x in w]
    if any(not -128 <= x <= 127 for x in q):
        raise ValueError("a weight does not fit in i8: raise l2")
    return {"weights": q, "bias": round(b * SCALE)}


def fold_of(site):
    return int(hashlib.sha256((FOLD_SALT + site).encode()).hexdigest(), 16) % FOLDS


def pick_threshold(scored, max_errors):
    """scored: (integer score, right) of the unique winners of dev, out of fold. Among the cuts with at most `max_errors` wrong winners
    `supported`, take the most right ones, then the fewest wrong ones, then the highest cut."""
    best = None
    for t in sorted({s for s, _ in scored}) + [max(s for s, _ in scored) + 1]:
        ok = sum(1 for s, y in scored if s >= t and y)
        bad = sum(1 for s, y in scored if s >= t and not y)
        if bad <= max_errors and (best is None or (ok, -bad, t) > best[0]):
            best = ((ok, -bad, t), t)
    return best[1]


def curve(scored):
    """(wrong, right, score) at each cut, from the highest score down: the trade-off of recall against incorrect `supported`."""
    pts, ok, bad = [], 0, 0
    ordered = sorted(scored, key=lambda x: -x[0])
    for i, (s, y) in enumerate(ordered):
        ok += y
        bad += not y
        if i == len(ordered) - 1 or ordered[i + 1][0] < s:
            pts.append((bad, ok, s))
    return pts


def tally(rows, status):
    t = dict.fromkeys(("cases", "present", "right", "correct", "errors", "ambiguous", "insufficient"), 0)
    for (c, r), st in zip(rows, status):
        t["cases"] += 1
        t["present"] += c["expected"] is not None
        t["right"] += r["right"]
        t["correct"] += st == "supported" and r["right"]
        t["errors"] += st == "supported" and not r["right"]
        t["ambiguous"] += st == "ambiguous"
        t["insufficient"] += st == "insufficient_evidence"
    return t


def line(name, t):
    recall = f"{t['correct'] / t['right']:.1%}" if t["right"] else "n/a"
    return f"| {name} | {t['cases']} | {t['right']} | {t['errors']} | {t['correct']} | {recall} | {t['ambiguous']} | {t['insufficient']} |"


def cv_table(rows, status):
    head = ["| variant | cases | top-1 right | incorrect `supported` | correct `supported` | recall | `ambiguous` | `insufficient_evidence` |", "|---|---:|---:|---:|---:|---:|---:|---:|"]
    return "\n".join(head + [line("rule", tally(rows, [r["status"] for _, r in rows])), line("model (out of fold)", tally(rows, status))])


def fit(rows, l2=0.003, steps=1500):
    """Only `dev` rows are read. The weights and the threshold come from cross-validation by site inside dev."""
    dev = [(c, r) for c, r in rows if c["split"] == "dev"]
    if not dev:
        raise ValueError("no dev rows")
    data = [(c["site"], active(r["features"]), float(r["right"])) for c, r in dev if unique_winner(r)]
    rule_errors = sum(r["status"] == "supported" and not r["right"] for _, r in dev)
    oof = []
    for k in range(FOLDS):
        w, b = fit_weights([(a, y) for s, a, y in data if fold_of(s) != k], l2, steps)
        part = quantize(w, b)
        oof += [((id_, score(part, a)), y) for id_, (s, a, y) in enumerate(data) if fold_of(s) == k]
    scored = [(s, bool(y)) for (_, s), y in oof]
    threshold = pick_threshold(scored, rule_errors)
    w, b = fit_weights([(a, y) for _, a, y in data], l2, steps)
    final = quantize(w, b)
    final["bias"] -= threshold
    by_case = {id_: s for (id_, s), _ in oof}
    status, n = [], 0
    for c, r in dev:
        if unique_winner(r):
            status.append("supported" if by_case[n] >= threshold else "ambiguous")
            n += 1
        else:
            status.append(r["status"] if r["status"] == "insufficient_evidence" else "ambiguous")
    return {
        "job": JOB, "schema_version": SCHEMA, "ranker_version": RANKER, "scale": SCALE, "l2": l2, "steps": steps, **final,
        "threshold_oof": threshold, "edges": EDGES, "features": KEYS,
        "trained_on": {"sites": len({c["site"] for c, _ in dev}), "cases": len(dev), "unique_winners": len(data), "rule_errors": rule_errors},
    }, cv_table(dev, status), curve(scored)


def rust_text(model):
    w = model["weights"]
    rows = "".join(f"    {', '.join(str(x) for x in w[i:i + 16])},\n" for i in range(0, len(w), 16))
    return (
        "// Written by tools/train-find-confidence.py. Do not edit.\n"
        f"pub const MODEL: Model = Model {{ job: {json.dumps(model['job'])}, schema: {model['schema_version']}, ranker: {model['ranker_version']},\n"
        f"    weights: [\n{rows}    ],\n"
        f"    bias: {model['bias']} }};\n"
    )


def parity(rows, model):
    """Cases where the build's bins, score or shadow verdict differ from this script's. The build logs the bins of its `BIN_EDGES`."""
    bad = []
    for c, r in rows:
        if r.get("shadow") is None:
            bad.append((c["id"], "no shadow verdict"))
            continue
        idx = active(r["features"])
        bins = tuple(i - o for i, o in zip(idx, OFFSETS))
        if tuple(r["features"]["bins"]) != bins:
            bad.append((c["id"], f"bins {r['features']['bins']} != {list(bins)}"))
        elif r["shadow"]["model"] != verdict(model, r):
            bad.append((c["id"], f"verdict {r['shadow']['model']} != {verdict(model, r)}"))
        elif r["shadow"]["score"] != score(model, idx) / SCALE:
            bad.append((c["id"], f"score {r['shadow']['score']} != {score(model, idx) / SCALE}"))
    return len(rows), bad


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("fit", "parity"):
        p = sub.add_parser(name)
        p.add_argument("cases")
        p.add_argument("run")
        if name == "fit":
            p.add_argument("--out", required=True)
            p.add_argument("--rust-out")
            p.add_argument("--l2", type=float, default=0.003)
            p.add_argument("--steps", type=int, default=1500)
        else:
            p.add_argument("weights")
            p.add_argument("--split", choices=("dev", "held_out"), default="dev")
    args = ap.parse_args()
    rows = load(args.cases, args.run)
    if args.cmd == "fit":
        model, table, pts = fit(rows, args.l2, args.steps)
        Path(args.out).write_text(json.dumps(model) + "\n")
        if args.rust_out:
            Path(args.rust_out).write_text(rust_text(model))
        print(table)
        print("\nout-of-fold trade-off (incorrect `supported`, correct `supported`, integer score):", [p for p in pts if p[0] % 5 == 0 or p[0] <= 3])
        return
    model = json.loads(Path(args.weights).read_text())
    if (model["job"], model["schema_version"], model["ranker_version"]) != (JOB, SCHEMA, RANKER):
        raise SystemExit("the weights are not for this trainer version")
    n, bad = parity([(c, r) for c, r in rows if c["split"] == args.split], model)
    print(f"{n} cases, {len(bad)} differ" + "".join(f"\n  case {i}: {why}" for i, why in bad[:10]))
    raise SystemExit(1 if bad else 0)


if __name__ == "__main__":
    main()
