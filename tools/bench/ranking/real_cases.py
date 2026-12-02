#!/usr/bin/env python3
"""Make find cases for the frozen real pages, each with an oracle that does not come from ranked find.

    python3 tools/bench/ranking/real_cases.py MANIFEST.jsonl PAGES_DIR SPLIT.json OUT.jsonl [--seed 1]

Present case: the target is a control of the page, found in the frozen file by its `data-fr` number. Its name is unique among the
controls of the page. The query is a loose phrase made from that name (synonyms, cut words, a verb around it), not the name itself
(except for a share of exact names). The oracle is the selector `[data-fr="N"]`.
Absent case: the query is a control that the page does not have, a plausible one for the kind of site (a pool), or a control of the page
with one word changed (a near miss). A full-DOM search of text, `aria-label`, `title`, `alt`, `value` and `placeholder` proves absence:
no element holds the whole phrase and no one control holds every content word of it. The oracle is null.
Every row has `oracle`: `dom` and `label_source`: `construction` (the gate may use it). The order field is a fixed shuffle: a prefix of
the file is a smaller corpus.
"""

import argparse
from html.parser import HTMLParser
import json
from pathlib import Path
import random
import re

VOID = {"area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"}
SKIP = {"script", "style", "template", "noscript", "head"}
ROLES = {"button", "link", "tab", "menuitem", "checkbox", "switch", "radio", "combobox", "searchbox", "textbox", "option"}
TEXT_INPUT = {"text", "search", "email", "tel", "url", "password", "number", "date", "time", "datetime-local", "month", "week", ""}
STOP = {"the", "a", "an", "of", "to", "in", "and", "for", "your", "our", "with", "on", "at", "by", "is", "this", "that", "my", "all"}


class Node:
    def __init__(self, tag, attrs, parent):
        self.tag, self.attrs, self.parent, self.kids = tag, dict(attrs), parent, []


class Tree(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.root = self.cur = Node("#root", [], None)
        self.nodes = []

    def handle_starttag(self, tag, attrs):
        node = Node(tag, [(k, v or "") for k, v in attrs], self.cur)
        self.cur.kids.append(node)
        self.nodes.append(node)
        if tag not in VOID:
            self.cur = node

    def handle_startendtag(self, tag, attrs):
        node = Node(tag, [(k, v or "") for k, v in attrs], self.cur)
        self.cur.kids.append(node)
        self.nodes.append(node)

    def handle_endtag(self, tag):
        n = self.cur
        while n is not None and n.tag != tag:
            n = n.parent
        if n is not None and n.parent is not None:
            self.cur = n.parent

    def handle_data(self, data):
        self.cur.kids.append(data)


def text_of(node, alt=True):
    out = []
    for kid in node.kids:
        if isinstance(kid, str):
            out.append(kid)
        elif kid.tag not in SKIP:
            if kid.tag == "img" and alt:
                out.append(kid.attrs.get("alt", ""))
            else:
                out.append(text_of(kid, alt))
    return " ".join("".join(out).split())


def hidden(node):
    while node is not None and node.parent is not None:
        a = node.attrs
        if "hidden" in a or a.get("aria-hidden") == "true" or (node.tag == "input" and a.get("type") == "hidden") \
                or re.search(r"display\s*:\s*none|visibility\s*:\s*hidden", a.get("style", ""), re.I):
            return True
        node = node.parent
    return False


def name_of(node, labels):
    a, tag = node.attrs, node.tag
    if a.get("aria-label"):
        return " ".join(a["aria-label"].split())
    if tag == "input":
        kind = a.get("type", "").lower()
        if kind in ("submit", "button", "reset"):
            return a.get("value") or {"submit": "Submit", "reset": "Reset"}.get(kind, "")
        if kind == "image":
            return a.get("alt", "")
        return labels.get(a.get("id", ""), "") or a.get("placeholder", "") or a.get("title", "")
    if tag in ("select", "textarea"):
        return labels.get(a.get("id", ""), "") or a.get("placeholder", "") or a.get("title", "")
    return text_of(node) or a.get("title", "")


def controls(tree):
    """(data-fr number, node, name, noun) of each control that has a name."""
    labels = {}
    for n in tree.nodes:
        if n.tag == "label" and n.attrs.get("for"):
            labels[n.attrs["for"]] = text_of(n, False)
    out = []
    for n in tree.nodes:
        a, tag = n.attrs, n.tag
        role = a.get("role", "")
        kind = a.get("type", "").lower()
        if tag == "a" and a.get("href", "").strip() and not a["href"].startswith("javascript"):
            noun = "link"
        elif tag == "button" or role in ("button", "tab", "menuitem", "switch") or tag == "summary" or (tag == "input" and kind in ("submit", "button", "reset", "image")):
            noun = "button"
        elif role == "link":
            noun = "link"
        elif (tag == "input" and kind in TEXT_INPUT) or tag in ("textarea", "select") or role in ("textbox", "searchbox", "combobox"):
            noun = "field"
        elif tag == "input" and kind in ("checkbox", "radio") or role in ("checkbox", "radio"):
            noun = "checkbox"
        else:
            continue
        if "data-fr" not in a or hidden(n):
            continue
        out.append((int(a["data-fr"]), n, name_of(n, labels), noun))
    return out


def tokens(text):
    return re.findall(r"[^\W_]+", text.lower())


def key(text):
    return " ".join(tokens(text))


def stem(word):
    return re.sub(r"(ing|ed|es|s|e)$", "", word) if len(word) > 4 else word


SYN = {"sign in": ["log in", "login"], "log in": ["sign in", "login"], "login": ["log in", "sign in"], "sign up": ["register", "create account"],
       "register": ["sign up", "create account"], "search": ["find"], "contact": ["get in touch", "contact us"], "contact us": ["get in touch"],
       "pricing": ["plans", "prices"], "plans": ["pricing"], "download": ["get"], "docs": ["documentation"], "documentation": ["docs"],
       "help": ["support"], "support": ["help"], "about": ["about us"], "about us": ["about"], "cart": ["basket"], "basket": ["cart"],
       "menu": ["navigation"], "more": ["next"], "next": ["next page", "more"], "previous": ["back", "prev"], "close": ["dismiss"],
       "submit": ["send"], "send": ["submit"], "home": ["main page"], "blog": ["articles", "posts"], "news": ["latest news"],
       "subscribe": ["sign up for updates"], "newsletter": ["email updates"], "careers": ["jobs"], "jobs": ["careers"],
       "privacy": ["privacy policy"], "terms": ["terms of service"], "settings": ["preferences"], "account": ["profile"],
       "free trial": ["try free", "start free"], "get started": ["start", "begin"], "learn more": ["read more", "details"],
       "read more": ["learn more", "details"], "donate": ["give", "support us"], "events": ["calendar"], "shop": ["store", "buy"],
       "products": ["catalog"], "login": ["sign in"], "log out": ["sign out"], "sign out": ["log out"], "forum": ["discussion"]}
VERBS = ["click", "open", "press", "tap", "choose", "select", "hit", "use"]
LEADS = ["go to", "find", "open", "look for", "navigate to", "show me", "click on"]

ABSENT_POOL = {
    "all": ["dark mode", "add to cart", "track my order", "book an appointment", "download the app", "reset password", "upload a file",
            "change language", "print this page", "share on twitter", "live chat", "buy now", "apply coupon", "view invoice",
            "delete account", "export to csv", "join the waitlist", "schedule a demo", "request a quote", "leave a review",
            "save for later", "compare products", "enable notifications", "text size", "play video", "checkout", "wishlist"],
    "news": ["add to cart", "buy tickets", "download invoice", "start free trial", "book a flight", "pricing plans", "api keys",
             "create a repository", "report a bug", "track package"],
    "shop": ["read the article", "subscribe to podcast", "view source code", "edit profile", "post a comment", "upvote", "cite this page",
             "download pdf", "view changelog", "sign in with github"],
    "docs": ["add to cart", "checkout", "buy now", "track order", "book a demo", "download invoice", "watch trailer", "donate", "shipping rates"],
    "gov": ["add to cart", "dark mode", "start free trial", "buy now", "download app", "join the waitlist", "create a repository", "upvote"],
    "forum": ["add to cart", "checkout", "start free trial", "pricing", "download invoice", "book a flight", "track order", "donate"],
    "saas": ["add to cart", "track order", "read the news", "view bus times", "submit a pull request", "post a reply", "apply for a visa",
             "renew license", "find a store", "view menu"],
    "search": ["add to cart", "checkout", "post a comment", "upvote", "create a team", "start free trial", "book a flight", "view invoice"],
    "dashboard": ["add to cart", "buy tickets", "track order", "apply for a visa", "post a reply", "view menu", "find a store"],
    "reference": ["add to cart", "checkout", "start free trial", "pricing", "upvote", "download app", "book a demo"],
    "travel": ["view source code", "api keys", "create a repository", "start free trial", "post a reply", "download pdf", "upvote"],
    "edu": ["add to cart", "track order", "view bus times", "create a repository", "post a reply", "upvote", "book a flight"],
    "nonprofit": ["add to cart", "track order", "start free trial", "book a flight", "view invoice", "create a repository", "upvote"],
}
NOUNS = ["invoice", "receipt", "report", "calendar", "wishlist", "gift card", "coupon", "warranty", "schedule", "timeline", "playlist", "inbox",
         "dashboard", "address book", "sitemap", "podcast", "webinar", "brochure", "reservation", "voucher"]
OTHER_VERBS = ["cancel", "delete", "export", "print", "upload", "unsubscribe", "rename", "archive", "duplicate", "refund", "transfer", "verify"]


def page_haystack(tree):
    """Every string a person or a locator could read: text and the label attributes of every element."""
    parts = []

    def walk(n):
        for k in ("aria-label", "title", "alt", "value", "placeholder", "aria-description", "name", "data-label"):
            if n.attrs.get(k):
                parts.append(n.attrs[k])
        for kid in n.kids:
            if isinstance(kid, str):
                parts.append(kid)
            elif kid.tag not in ("script", "style"):
                walk(kid)

    walk(tree.root)
    return key(" ".join(parts))


def absent(query, haystack, ctrl_tokens):
    """True when the page has no element with the phrase and no control with every content word of it."""
    k = key(query)
    if f" {k} " in f" {haystack} ":
        return False
    content = {stem(t) for t in tokens(query) if t not in STOP}
    return bool(content) and not any(content <= toks for toks in ctrl_tokens)


def phrase(name, rng):
    toks = tokens(name)
    low = " ".join(toks)
    roll = rng.random()
    if roll < 0.18:
        return low
    if roll < 0.43 and any(f" {k} " in f" {low} " for k in SYN):
        for k, v in SYN.items():
            if f" {k} " in f" {low} ":
                return f" {low} ".replace(f" {k} ", f" {rng.choice(v)} ").strip()
    if roll < 0.63 and len(toks) > 3:
        return " ".join(toks[:rng.randint(2, 4)])
    if roll < 0.83:
        keep = [t for t in toks if t not in STOP] or toks
        return " ".join(keep[:3])
    if len(toks) >= 3:
        n = rng.randint((len(toks) + 1) // 2, len(toks) - 1)
        idx = sorted(rng.sample(range(len(toks)), n))
        return " ".join(toks[i] for i in idx)
    return low


def wrap(p, noun, rng):
    roll = rng.random()
    if roll < 0.40:
        return p
    if roll < 0.55:
        return f"{rng.choice(VERBS)} {p}"
    if roll < 0.70:
        return f"{p} {noun}"
    if roll < 0.80:
        return f"{rng.choice(VERBS)} the {p} {noun}"
    if roll < 0.90:
        return f"{rng.choice(LEADS)} {p}"
    return f"the {p} {noun}"


def near_miss(name, rng):
    toks = tokens(name)
    if not 1 <= len(toks) <= 4:
        return None
    if len(toks) == 1:
        return f"{rng.choice(OTHER_VERBS)} {toks[0]}"
    if rng.random() < 0.5:
        return " ".join([*toks[:-1], rng.choice(NOUNS)])
    return " ".join([rng.choice(OTHER_VERBS), *toks[1:]])


def cases_for(page, tree, rng, n_present, n_pool, n_near):
    ctrls = controls(tree)
    haystack = page_haystack(tree)
    ctrl_tokens = [{stem(t) for t in tokens(name)} for _, _, name, _ in ctrls]
    keys = {}
    for _, _, name, _ in ctrls:
        keys[key(name)] = keys.get(key(name), 0) + 1
    usable = [c for c in ctrls if keys[key(c[2])] == 1 and 1 <= len(tokens(c[2])) <= 10 and len(c[2]) <= 70 and re.search(r"[^\W\d_]", c[2])
              and "data-fr" not in c[2] and "ago" not in tokens(c[2]) and sum(t.isdigit() for t in tokens(c[2])) * 2 < len(tokens(c[2]))]
    if len(ctrls) < 8 or len(usable) < 4:
        return []
    rows = []
    # Present targets, spread over short, middle and long names.
    buckets = [[c for c in usable if lo <= len(tokens(c[2])) <= hi] for lo, hi in ((1, 2), (3, 5), (6, 10))]
    for b in buckets:
        rng.shuffle(b)
    rows, i, spins = [], 0, 0
    while len(rows) < n_present and any(buckets) and spins < 200:
        spins += 1
        b = buckets[i % 3]
        i += 1
        if not b:
            continue
        fr, _, name, noun = b.pop()
        p = phrase(name, rng)
        # A control that is not the target and is named like the phrase makes the oracle doubtful ("about us" for "About"): drop the case.
        if any(f != fr and key(n) == key(p) for f, _, n, _ in ctrls):
            continue
        rows.append({"query": wrap(p, noun, rng), "phrase": p, "expected": f'[data-fr="{fr}"]', "case_kind": "present", "name": name})
    # Absent: pool controls of the kind of site, then near misses of real names.
    pool = ABSENT_POOL.get(page["kind"], []) + ABSENT_POOL["all"]
    rng.shuffle(pool)
    got = 0
    for q in pool:
        if got >= n_pool:
            break
        if absent(q, haystack, ctrl_tokens):
            rows.append({"query": wrap(q, "button", rng) if rng.random() < 0.4 else q, "expected": None, "case_kind": "absent_pool"})
            got += 1
    got, tries = 0, 0
    shuffled = usable[:]
    rng.shuffle(shuffled)
    for _, _, name, noun in shuffled:
        if got >= n_near or tries > 60:
            break
        tries += 1
        q = near_miss(name, rng)
        if q and absent(q, haystack, ctrl_tokens):
            rows.append({"query": wrap(q, noun, rng) if rng.random() < 0.4 else q, "expected": None, "case_kind": "absent_near", "name": name})
            got += 1
    for r in rows:
        r.update(site=page["site"], site_kind=page["kind"], page=page["page"], sha256=page["sha256"], url=page["url"],
                 oracle="dom", label_source="construction")
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("pages", type=Path)
    parser.add_argument("split", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--present", type=int, default=9)
    parser.add_argument("--pool", type=int, default=3)
    parser.add_argument("--near", type=int, default=3)
    parser.add_argument("--limit", type=int, default=4000, help="write only the first N cases of the order (0: all)")
    args = parser.parse_args()
    split = json.loads(args.split.read_text())
    part = {s: "held_out" for s in split["held_out"]} | {s: "dev" for s in split["dev"]}
    pages = [json.loads(line) for line in args.manifest.read_text().splitlines()]
    rows = []
    for page in pages:
        if page["site"] not in part:
            continue
        tree = Tree()
        tree.feed((args.pages / f"{page['page']}.html").read_text())
        tree.close()
        rng = random.Random(f"{args.seed}:{page['sha256']}")
        rows += cases_for(page, tree, rng, args.present, args.pool, args.near)
    order = list(range(len(rows)))
    random.Random(f"{args.seed}:order").shuffle(order)
    for rank, i in enumerate(order):
        rows[i]["order"] = rank
        rows[i]["split"] = part[rows[i]["site"]]
    for i, row in enumerate(rows):
        row["id"] = i
    made = len(rows)
    rows = [r for r in rows if not args.limit or r["order"] < args.limit]
    args.out.write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows))
    print(f"{made} cases made")
    absent_n = sum(r["expected"] is None for r in rows)
    print(f"{len(rows)} cases, {absent_n} absent ({absent_n / max(len(rows), 1):.0%}), {len({r['site'] for r in rows})} sites")


if __name__ == "__main__":
    main()
