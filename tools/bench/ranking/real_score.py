#!/usr/bin/env python3
"""Score the rule and the shadow model on the real-page cases, per split, and apply the lab gate.

    python3 tools/bench/ranking/real_score.py CASES.jsonl RESULTS.jsonl [--label Linux] [--exclude IDS.json] [--max-order N]

A case counts when its run has no error and (for a present case) its target was found. `--exclude` takes a JSON list of case ids whose oracle
an audit found wrong. Rule error: `supported` and the first match is not the target, or there is no target. The model verdict is the
`shadow.model` of the same reply. Gate (FINAL-model.md): the model cuts rule errors by at least 25% and keeps at least 95% of the
correct `supported`, and the held-out set has at least 100 rule errors (40 per OS).
"""

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path

COLS = "| cases | present | top-1 right | correct `supported` | incorrect `supported` | `ambiguous` | `insufficient_evidence` | recall |"


def head(label):
    """A table header: `label` may hold `|` to make several leading columns."""
    return f"| {label} {COLS}\n|{'---|' * (label.count('|') + 1)}{'---:|' * 8}"


CUT, KEEP, MIN_ERRORS, MIN_PER_OS = 0.25, 0.95, 100, 40


def load(cases_path, results_path, exclude=(), max_order=None):
    cases = {c["id"]: c for c in map(json.loads, Path(cases_path).read_text().splitlines())}
    out = []
    for line in Path(results_path).read_text().splitlines():
        r = json.loads(line)
        c = cases[r["id"]]
        if "error" in r or r.get("unreachable") or r["id"] in exclude or r.get("status") is None:
            continue
        if max_order is not None and c["order"] >= max_order:
            continue
        out.append((c, r))
    return out


def verdict(r, arm):
    return r["status"] if arm == "rule" else (r.get("shadow") or {}).get("model", r["status"])


def tally(rows, arm):
    t = Counter()
    for c, r in rows:
        v = verdict(r, arm)
        t["cases"] += 1
        t["present"] += c["expected"] is not None
        t["right"] += r["right"]
        t["correct"] += v == "supported" and r["right"]
        t["errors"] += v == "supported" and not r["right"]
        t["ambiguous"] += v == "ambiguous"
        t["insufficient"] += v == "insufficient_evidence"
    return t


def line(name, t):
    recall = f"{t['correct'] / t['right']:.1%}" if t["right"] else "n/a"
    return f"| {name} | {t['cases']} | {t['present']} | {t['right']} | {t['correct']} | {t['errors']} | {t['ambiguous']} | {t['insufficient']} | {recall} |"


def gate(rule, model):
    cut = 1 - model["errors"] / rule["errors"] if rule["errors"] else None
    keep = model["correct"] / rule["correct"] if rule["correct"] else None
    return cut, keep


def mistakes(rows):
    """Model mistakes grouped by kind and binned vector. wrong_supported: the model says `supported` on a wrong top-1 or on an absent
    target. lost_correct: the rule says `supported` on a right top-1 and the model does not."""
    groups = defaultdict(list)
    for c, r in rows:
        rule, model = verdict(r, "rule"), verdict(r, "model")
        bins = tuple((r.get("features") or {}).get("bins") or ())
        if model == "supported" and not r["right"]:
            groups[("wrong_supported", bins)].append((c, r))
        elif rule == "supported" and r["right"] and model != "supported":
            groups[("lost_correct", bins)].append((c, r))
    return sorted(groups.items(), key=lambda kv: -len(kv[1]))


def show_mistakes(rows, n=20):
    lines = ["| # | kind | count | bins (role, name, context, margin, tied, candidates, coverage, exact, extra words) | example query | example pick |", "|---:|---|---:|---|---|---|"]
    for i, ((kind, bins), items) in enumerate(mistakes(rows)[:n], 1):
        c, r = items[0]
        lines.append(f"| {i} | {kind} | {len(items)} | {list(bins)} | {c['query']} | {r.get('pick_name')} |")
    return "\n".join(lines)


def checkpoints(cases_path, results_path, exclude):
    rows = load(cases_path, results_path, exclude)
    rows.sort(key=lambda cr: cr[0]["order"])
    lines = ["| first N cases of the order | scored | held-out cases | held-out rule errors | dev rule errors |", "|---:|---:|---:|---:|---:|"]
    for k in range(1000, 4001, 1000):
        part = [cr for cr in rows if cr[0]["order"] < k]
        ho = [cr for cr in part if cr[0]["split"] == "held_out"]
        lines.append(f"| {k} | {len(part)} | {len(ho)} | {tally(ho, 'rule')['errors']} | {tally([cr for cr in part if cr[0]['split'] == 'dev'], 'rule')['errors']} |")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cases")
    parser.add_argument("results")
    parser.add_argument("--label", default="Linux")
    parser.add_argument("--exclude")
    parser.add_argument("--max-order", type=int)
    parser.add_argument("--mistakes", type=int, default=20)
    args = parser.parse_args()
    exclude = set(json.loads(Path(args.exclude).read_text())) if args.exclude else set()
    rows = load(args.cases, args.results, exclude, args.max_order)
    parts = {"all": rows, "dev": [cr for cr in rows if cr[0]["split"] == "dev"], "held out": [cr for cr in rows if cr[0]["split"] == "held_out"]}
    print(f"## {args.label}\n")
    print(f"{len({c['site'] for c, _ in rows})} sites, {len({c['page'] for c, _ in rows})} pages, {len(rows)} scored cases, "
          f"{sum(c['expected'] is None for c, _ in rows) / max(len(rows), 1):.0%} absent\n")
    print(head("split | variant"))
    for name, part in parts.items():
        for arm in ("rule", "model"):
            t = tally(part, arm)
            print(line(f"{name} | {arm}", t))
    ho_rule, ho_model = tally(parts["held out"], "rule"), tally(parts["held out"], "model")
    cut, keep = gate(ho_rule, ho_model)
    print("\nHeld-out gate numbers: incorrect `supported` rule {} -> model {} (cut {}), correct `supported` rule {} -> model {} (kept {}).".format(
        ho_rule["errors"], ho_model["errors"], f"{cut:.1%}" if cut is not None else "n/a", ho_rule["correct"], ho_model["correct"], f"{keep:.1%}" if keep is not None else "n/a"))
    if ho_rule["errors"] < MIN_PER_OS:
        print(f"Verdict {args.label}: NOT ENOUGH RULE ERRORS ({ho_rule['errors']} < {MIN_PER_OS} per OS).")
    elif cut is not None and keep is not None and cut >= CUT and keep >= KEEP:
        print(f"Verdict {args.label}: PASS.")
    else:
        print(f"Verdict {args.label}: FAIL (needs cut >= {CUT:.0%} and kept >= {KEEP:.0%}).")
    print("\n### Corpus growth\n")
    print(checkpoints(args.cases, args.results, exclude))
    print("\n### Per site kind, held out\n")
    kinds = sorted({c["site_kind"] for c, _ in parts["held out"]})
    print(head("site kind | variant"))
    for k in kinds:
        for arm in ("rule", "model"):
            print(line(f"{k} | {arm}", tally([cr for cr in parts["held out"] if cr[0]["site_kind"] == k], arm)))
    print("\n### Per case kind, held out\n")
    print(head("case kind | variant"))
    for k in sorted({c["case_kind"] for c, _ in parts["held out"]}):
        for arm in ("rule", "model"):
            print(line(f"{k} | {arm}", tally([cr for cr in parts["held out"] if cr[0]["case_kind"] == k], arm)))
    print(f"\n### Top {args.mistakes} model mistakes on the development sites\n")
    print(show_mistakes(parts["dev"], args.mistakes))
    print("\n### Model mistakes on the held-out sites (read only, never tune on them)\n")
    print(show_mistakes(parts["held out"], 10))


if __name__ == "__main__":
    main()
