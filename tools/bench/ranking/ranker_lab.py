#!/usr/bin/env python3
"""Ranker lab: learn which candidate of a ranked find is the target, from a `real_run.py --dump` run.

    uv run --with scikit-learn --with model2vec python3 tools/bench/ranking/ranker_lab.py CASES.jsonl RUN.jsonl TABLE_DIR [--held-out]

TABLE_DIR is a model2vec table (potion-base-8M, MIT). The default scores the development sites with 5-fold cross-validation by site.
`--held-out` fits on all development sites and scores the held-out sites once. Use it only for a frozen model.

Labels of a present case:
- hidden: the target is not a candidate (no visible box: a closed menu, `display: none`). No ranker can pick it.
- ambiguous: another control holds every word of the phrase, or has the same name as the target, and the target's name is not exactly
  the phrase. The phrase does not tell the two apart.
- clean: the rest. The score that counts is top-1 on clean cases.
"""

import argparse
import json
import math
import re
import sys

FILL = set("the a an to of on in for with and or go click tap press hit select choose open find look navigate link button page menu tab item "
           "icon field option at by my your our me show use".split())
CONTROL = {"link", "button", "textbox", "searchbox", "combobox", "checkbox", "radio", "menuitem", "tab", "switch", "option", "slider",
           "spinbutton", "menuitemcheckbox", "menuitemradio", "treeitem"}
ROLES = ["link", "button", "textbox", "searchbox", "combobox", "checkbox", "menuitem", "tab", "heading", "img", "navigation", "group",
         "listitem", "generic", "region", "article", "search", "rowheader", "menu", "option"]
PLACES = ["navigation", "banner", "contentinfo", "main", "search", "form", "dialog", "listitem", "article", "row", "group", "region",
          "complementary"]
ROLE_WORDS = {"button": {"button"}, "link": {"link"}, "tab": {"tab"}, "menu": {"menuitem", "menu"}, "field": {"textbox", "searchbox", "combobox"},
              "box": {"textbox", "searchbox", "combobox", "checkbox"}, "checkbox": {"checkbox"}}


def toks(s):
    return re.findall(r"\w+", (s or "").lower())


def stem(w):
    return w[:-1] if len(w) > 3 and w.endswith("s") and not w.endswith("ss") else w


def words(s):
    return [stem(w) for w in toks(s)]


def content(ws):
    return [w for w in ws if w not in FILL] or ws


def href(c):
    for f in c["flags"]:
        if f.startswith("href="):
            return " ".join(re.findall(r"[a-z]{2,}", f[5:].lower().split("?")[0]))
    return ""


def label(phrase, target, cands):
    """clean or ambiguous, for a target that is a candidate."""
    q, t = set(content(words(phrase))), set(words(target["name"]))
    for c in cands:
        if c is target or c["role"] not in CONTROL:
            continue
        n = set(words(c["name"]))
        if t and n == t:
            return "ambiguous"
        if q and q <= n and q <= t and t != q:
            return "ambiguous"
    return "clean"


def load(cases_path, run_path, split):
    cases = {c["id"]: c for c in map(json.loads, open(cases_path))}
    out, counts = [], {"clean": 0, "ambiguous": 0, "hidden": 0}
    for r in map(json.loads, open(run_path)):
        k = cases[r["id"]]
        if k["split"] != split or k["case_kind"] != "present" or "all" not in r:
            continue
        want = k["expected"].split('"')[1]
        t = [c for c in r["all"] if c["fr"] == want]
        if not t:
            counts["hidden"] += 1
            continue
        lab = label(k["phrase"], t[0], r["all"])
        counts[lab] += 1
        out.append((k, r["all"], want, lab, r["right"]))
    return out, counts


def features(rows, table):
    """One row per candidate: word match, table similarity, role, place, box, and the gap to the best candidate of the same find."""
    import numpy as np
    texts = set()
    for k, cands, *_ in rows:
        texts.add(" ".join(content(toks(k["query"]))))
        for c in cands:
            texts |= {c["name"][:200], (c["name"][:200] + " " + c["context"])[:300], href(c)}
    texts = sorted(texts)
    emb = table.encode(texts)
    emb = emb / np.maximum(np.linalg.norm(emb, axis=1, keepdims=True), 1e-9)
    at = {t: i for i, t in enumerate(texts)}
    X, y, group, case = [], [], [], []
    for k, cands, want, _, _ in rows:
        qc = set(content(words(k["query"])))
        qv = emb[at[" ".join(content(toks(k["query"])))]]
        qroles = set().union(*[ROLE_WORDS.get(w, set()) for w in toks(k["query"])])
        F = []
        for c in cands:
            n = words(c["name"])
            ns, cx, hs = set(n), set(words(c["context"])), set(words(href(c)))
            cov = len(qc & ns) / len(qc)
            prec = len(qc & ns) / len(ns) if ns else 0.0
            s1 = float(emb[at[c["name"][:200]]] @ qv)
            s2 = float(emb[at[(c["name"][:200] + " " + c["context"])[:300]]] @ qv)
            s3 = float(emb[at[href(c)]] @ qv) if href(c) else 0.0
            box = c["rect"] or [0, 0, 0, 0]
            place = c["place"].split(" ")[0] if c["place"] else ""
            F.append([cov, prec, cov * prec, float(ns == qc), len(qc & cx) / len(qc), len(qc & hs) / len(qc), float(not ns), math.log1p(len(n)),
                      s1, s2, s3, float(c["role"] in CONTROL), float(bool(qroles) and c["role"] in qroles), float(box[1] < 0),
                      math.log1p(max(box[2] * box[3], 0)), min(max(box[1], 0), 20000) / 20000, *c["features"]]
                     + [float(c["role"] == x) for x in ROLES] + [float(place == x) for x in PLACES])
        F = np.array(F)
        rel = []
        for j in (0, 1, 2, 8, 9, 10):
            col = F[:, j]
            rel += [col - col.max(), (col >= col.max() - 1e-9).astype(float)]
        F = np.c_[F, np.array(rel).T, np.full(len(F), math.log1p(len(F)))]
        X += list(F)
        y += [c["fr"] == want for c in cands]
        group += [k["site"]] * len(cands)
        case += [k["id"]] * len(cands)
    return np.array(X), np.array(y), np.array(group), np.array(case)


def model():
    from sklearn.linear_model import LogisticRegression
    from sklearn.pipeline import make_pipeline
    from sklearn.preprocessing import StandardScaler
    return make_pipeline(StandardScaler(), LogisticRegression(max_iter=5000, C=0.1))


def top1(scores, y, case):
    best = {}
    for i, cid in enumerate(case):
        if cid not in best or scores[i] > scores[best[cid]]:
            best[cid] = i
    return {cid: bool(y[i]) for cid, i in best.items()}


def report(name, rows, ok):
    import numpy as np
    labs = {k["id"]: lab for k, _, _, lab, _ in rows}
    clean = [v for cid, v in ok.items() if labs[cid] == "clean"]
    now = [right for k, _, _, lab, right in rows if lab == "clean"]
    print(f"{name}: clean {len(clean)} cases, ranker top-1 {np.mean(clean):.1%} ({len(clean) - sum(clean)} wrong); "
          f"current ranked find {np.mean(now):.1%}; all labels {np.mean(list(ok.values())):.1%}")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("cases")
    p.add_argument("run")
    p.add_argument("table")
    p.add_argument("--held-out", action="store_true")
    a = p.parse_args()
    import numpy as np
    from model2vec import StaticModel
    table = StaticModel.from_pretrained(a.table)
    dev, counts = load(a.cases, a.run, "dev")
    print("dev labels:", counts)
    X, y, g, case = features(dev, table)
    if not a.held_out:
        from sklearn.model_selection import GroupKFold
        s = np.zeros(len(y))
        for tr, te in GroupKFold(5).split(X, y, g):
            s[te] = model().fit(X[tr], y[tr]).predict_proba(X[te])[:, 1]
        report("dev, 5-fold by site", dev, top1(s, y, case))
        return
    m = model().fit(X, y)
    held, counts = load(a.cases, a.run, "held_out")
    print("held-out labels:", counts)
    Xh, yh, _, ch = features(held, table)
    report("held out", held, top1(m.predict_proba(Xh)[:, 1], yh, ch))


if __name__ == "__main__":
    sys.exit(main())
