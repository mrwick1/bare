import json
from pathlib import Path
import random
import sys

sys.path.insert(0, str(Path(__file__).parent))
import real_cases
import real_freeze
import real_score

HTML = ('<html><body><a href="/login" data-fr="1">Sign in</a><a href="/a" data-fr="2">Pricing</a><a href="/b" data-fr="3">Pricing</a>'
        '<button data-fr="4">Download PDF</button><button data-fr="5" style="display:none">Hidden thing</button>'
        '<input data-fr="6" type="text" placeholder="Search docs"><p>About our team</p>' + "".join(f'<a href="/{i}" data-fr="{10 + i}">Page {i} news</a>' for i in range(8)) + "</body></html>")


def tree():
    t = real_cases.Tree()
    t.feed(HTML)
    t.close()
    return t


def test_annotate_numbers_every_start_tag_in_order():
    out = real_freeze.annotate('<div><a href="x">a</a><br/><img src=y><p>t</p></div>')
    assert out == '<div data-fr="0"><a href="x" data-fr="1">a</a><br data-fr="2"/><img src=y data-fr="3"><p data-fr="4">t</p></div>'


def test_clean_removes_scripts_and_external_references():
    out = real_freeze.clean('<script>x()</script><img src="http://a/b.png" alt="k"><style>a{background:url(https://c/d.png)}</style>')
    assert "script" not in out and "http" not in out and 'alt="k"' in out


def test_controls_skip_hidden_and_name_inputs():
    names = {c[0]: c[2] for c in real_cases.controls(tree())}
    assert 5 not in names and names[1] == "Sign in" and names[6] == "Search docs"


def test_absence_needs_no_phrase_and_no_control_with_every_word():
    t = tree()
    hay = real_cases.page_haystack(t)
    toks = [{real_cases.stem(w) for w in real_cases.tokens(c[2])} for c in real_cases.controls(t)]
    assert real_cases.absent("add to cart", hay, toks)
    assert not real_cases.absent("download pdf", hay, toks)
    assert not real_cases.absent("about our team", hay, toks)


def test_cases_have_unique_targets_and_are_deterministic():
    page = {"site": "s", "kind": "news", "page": "p", "sha256": "h", "url": "u"}
    a = real_cases.cases_for(page, tree(), random.Random(1), 4, 2, 1)
    assert a == real_cases.cases_for(page, tree(), random.Random(1), 4, 2, 1)
    present = [r for r in a if r["expected"]]
    assert present and all(r["expected"] not in ('[data-fr="2"]', '[data-fr="3"]') for r in present)
    assert all(r["label_source"] == "construction" for r in a)


def test_split_is_frozen_and_disjoint():
    split = json.loads((Path(__file__).parent / "real-split.json").read_text())
    assert set(split["dev"]).isdisjoint(split["held_out"])
    assert 0.25 < len(split["held_out"]) / (len(split["dev"]) + len(split["held_out"])) < 0.35


def test_gate_arithmetic():
    rule = {"errors": 26, "correct": 50, "right": 100}
    assert real_score.gate(rule, {"errors": 26, "correct": 65, "right": 100}) == (True, True)
    assert real_score.gate(rule, {"errors": 27, "correct": 65, "right": 100}) == (False, True)
    assert real_score.gate(rule, {"errors": 20, "correct": 64, "right": 100}) == (True, False)
