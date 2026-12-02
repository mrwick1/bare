#!/usr/bin/env python3
"""Generate the hard find fixtures: 40 seeded families, each case with its oracle declared up front.

A case is one page of buttons, each in a group, and a task phrase "<Verb> <Adjective> <Noun>". The target is the one button whose group
is exactly "<Adjective> <Noun>" and whose name is the verb. `expected` is its index, or null when the page has no such button. A group
with a qualifier ("Red Atlas Annex"), another noun, or another verb is not the target. The oracle comes from the case builder, never from
the ranker. The generator is deterministic for a seed.

    python3 tools/bench/ranking/hard_cases.py OUT.jsonl [--seed 1] [--per-family 25]
"""

import argparse
import json
from pathlib import Path
import random

FAMILIES = {
    "pharmacy": ("refill", "collect", "transfer"), "airline": ("board", "upgrade", "rebook"), "hotel": ("extend", "release", "confirm"),
    "cinema": ("purchase", "redeem", "refund"), "gym": ("freeze", "resume", "enroll"), "bank": ("deposit", "withdraw", "approve"),
    "postal": ("dispatch", "redirect", "insure"), "school": ("admit", "graduate", "excuse"), "hospital": ("schedule", "discharge", "escort"),
    "garage": ("service", "inspect", "tow"), "rental": ("unlock", "lease", "assign"), "festival": ("attend", "volunteer", "sponsor"),
    "theatre": ("preorder", "exchange", "gift"), "zoo": ("adopt", "feed", "donate"), "farm": ("harvest", "plant", "irrigate"),
    "kitchen": ("simmer", "plate", "garnish"), "studio": ("mix", "master", "publish"), "newsroom": ("edit", "embargo", "retract"),
    "court": ("file", "appeal", "summon"), "council": ("vote", "propose", "amend"), "harbor": ("moor", "dock", "launch"),
    "depot": ("load", "unload", "stack"), "lab": ("sample", "assay", "calibrate"), "observatory": ("observe", "align", "expose"),
    "workshop": ("weld", "polish", "sand"), "bakery": ("bake", "glaze", "slice"), "florist": ("arrange", "wrap", "deliver"),
    "petshop": ("groom", "vaccinate", "microchip"), "daycare": ("dropoff", "nap", "weigh"), "camping": ("pitch", "hike", "ignite"),
    "gallery": ("curate", "loan", "restore"), "archive": ("digitize", "catalog", "shred"), "telecom": ("activate", "suspend", "port"),
    "utility": ("meter", "reconnect", "disconnect"), "taxi": ("hail", "ride", "rate"), "parking": ("validate", "ticket", "vacate"),
    "conference": ("badge", "speak", "moderate"), "tournament": ("seed", "bracket", "forfeit"), "surgery": ("triage", "prescribe", "sedate"),
    "election": ("ballot", "canvass", "certify"),
}
ADJECTIVES = "red blue green amber silver golden north south east west coastal alpine urban rural cedar maple ivory scarlet violet hollow bright quiet rapid lunar".split()
NOUNS = "atlas magazine archive garden bridge lantern compass harvest meadow summit orchard canyon island harbor tower market valley forest river castle mirror engine voyage letter".split()
QUALIFIERS = "annex deluxe junior basic premium legacy".split()
# Words of a long query. None ends in s, e, ed or ing, so the stem of one never meets the stem of another.
DESCRIPTORS = ("hardcover paperback pocket folio quarto octavo linen leather velvet cloth vellum matte glossy mono duplex triple single double giant "
               "mini micro grand royal imperial classic modern ancient formal casual compact").split()
# Per family: the case kinds, in order. A family of N cases repeats them.
KINDS = (["clear"] * 6 + ["close"] * 4 + ["single_present"] * 2 + ["single_absent_verb", "single_absent_none"]
         + ["absent_superset", "absent_partial", "absent_wrong_verb", "absent_none", "absent_tie", "absent_partial"]
         + ["many_present"] * 3 + ["many_absent"] * 2)


def title(words):
    return " ".join(w.capitalize() for w in words)


class Family:
    def __init__(self, name, seed):
        self.name, self.verbs = name, FAMILIES[name]
        self.rng = random.Random(f"{seed}/{name}")
        # The names of this family have 2 or 3 words, and its filler rows have the verb of the task with some chance.
        self.size = self.rng.choice((2, 3))
        self.same_verb = self.rng.choice((0.5, 0.8, 1.0))
        adjectives, nouns = self.rng.sample(ADJECTIVES, 8 if self.size == 2 else 6), self.rng.sample(NOUNS, 8 if self.size == 2 else 6)
        self.pool = [(a, b) for a in adjectives for b in nouns] if self.size == 2 else \
            [(a, c, b) for a in adjectives for c in adjectives if a != c for b in nouns]

    def entity(self):
        return self.rng.choice(self.pool)

    def others(self, target, n, shared):
        """n distinct entities that are not `target`. `shared` is the count of words that each has in common with it: 0 is `unrelated`;
        "near" is one word short of the target, and a list that is longer than that holds more with fewer words in common."""
        have = lambda e: len(set(e) & set(target))
        if shared == "near":
            near = [e for e in self.pool if have(e) == self.size - 1]
            rest = [e for e in self.pool if e != target and e not in near]
            return self.rng.sample(near, min(n, len(near))) + self.rng.sample(rest, max(0, n - len(near)))
        return self.rng.sample([e for e in self.pool if e != target and (shared == "any" or have(e) == shared)], n)


def case(fam, kind):
    rng = fam.rng
    verb = rng.choice(fam.verbs)
    other_verbs = [v for v in fam.verbs if v != verb]
    target = fam.entity()
    query = title((verb, *target))
    group = target  # the group words of the target button
    rows = []  # (group words, button verb)
    expected = None  # the row that is the target

    def rest(n, mode="any", same_verb=None):
        same_verb = fam.same_verb if same_verb is None else same_verb
        return [(e, verb if rng.random() < same_verb else rng.choice(other_verbs)) for e in fam.others(target, n, mode)]

    if kind == "clear":
        rows = rest(rng.randint(2, 8), "any") + [(target, verb)]
        expected = len(rows) - 1
    elif kind == "close":
        # A long query. The target group has all of its words, a rival lacks one: the weighted gap is 3 over the words of the query, 0.25 or less.
        words = rng.sample(DESCRIPTORS, 10)
        full = (*target, *words[:9])  # 11 or 12 words
        query, group = title((verb, *full)), full
        spare = words[9]
        rival_words = list(full)
        rival_words[rng.randrange(len(target), len(full))] = spare
        noise = [(tuple(rng.sample(DESCRIPTORS, 6)), verb) for _ in range(rng.randint(0, 3))]
        rows = [(full, verb), (tuple(rival_words), verb)] + noise
        expected = 0
    elif kind == "single_present":
        rows, expected = [(target, verb)], 0
    elif kind == "single_absent_verb":
        rows = [(fam.others(target, 1, "any")[0], verb)]
    elif kind == "single_absent_none":
        rows = [(target, other_verbs[0])]
    elif kind == "absent_superset":
        rows = rest(rng.randint(3, 8), 0) + [((*target, rng.choice(QUALIFIERS)), verb)]
    elif kind == "absent_partial":
        rows = rest(rng.randint(3, 8), 0) + [(fam.others(target, 1, rng.randrange(1, fam.size))[0], verb)]
    elif kind == "absent_wrong_verb":
        rows = rest(rng.randint(3, 8), 0, 1.0) + [(target, other_verbs[0]), (fam.others(target, 1, fam.size - 1)[0], verb)]
    elif kind == "absent_none":
        rows = [(e, rng.choice(other_verbs)) for e in fam.others(target, rng.randint(3, 8), 0)]
    elif kind == "absent_tie":
        near = fam.others(target, 3, fam.size - 1)
        rows = [(e, verb) for e in near[: rng.randint(2, 3)]] + rest(rng.randint(2, 5), 0)
    elif kind == "many_present":
        rows = rest(rng.randint(9, 39), "near", 1.0)
        rows += [(target, verb)]
        expected = len(rows) - 1
    elif kind == "many_absent":
        rows = rest(rng.randint(9, 39), "near", 1.0)
        rows.append(((*target, rng.choice(QUALIFIERS)), verb))
    else:
        raise ValueError(kind)

    order = list(range(len(rows)))
    rng.shuffle(order)
    rows = [rows[i] for i in order]
    if expected is not None:
        expected = order.index(expected)
    cands = [{"group": title(g), "name": title((v,))} for g, v in rows]
    assert len(cands) == len({(c["group"], c["name"]) for c in cands}), (fam.name, kind, cands)
    exact = [i for i, (g, v) in enumerate(rows) if tuple(g) == group and v == verb]
    assert exact == ([] if expected is None else [expected]), (fam.name, kind, rows)
    return {"site": fam.name, "kind": kind, "query": query, "candidates": cands, "expected": expected}


def generate(seed=1, per_family=25):
    out = []
    for name in FAMILIES:
        fam = Family(name, seed)
        out += [case(fam, KINDS[i % len(KINDS)]) for i in range(per_family)]
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--per-family", type=int, default=25)
    args = parser.parse_args()
    args.out.write_text("".join(json.dumps(r) + "\n" for r in generate(args.seed, args.per_family)))


if __name__ == "__main__":
    main()
