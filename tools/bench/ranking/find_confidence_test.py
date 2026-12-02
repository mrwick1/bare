import importlib.util
import json
from pathlib import Path
import random
import tempfile

import pytest

PATH = Path(__file__).resolve().parents[2] / "train-find-confidence.py"
spec = importlib.util.spec_from_file_location("find_trainer", PATH)
trainer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(trainer)


def case(i, site, ok, extra, margin=3, tied=1, status="supported"):
    """A fixture row and its result. `extra` is the bin of extra_words; `margin` the bin of the margin."""
    bins = [0, 1, 6, margin, 0, 2, 6, 0, extra]
    row = {"site": site, "kind": "clear", "expected": 0}
    got = {"case": i, "pick": 0 if ok else 1, "status": status, "features": {"bins": bins, "tied_best": tied}, "shadow": None}
    return row, got


def write(tmp, pairs, dev, held):
    (tmp / "f.jsonl").write_text("".join(json.dumps(r) + "\n" for r, _ in pairs))
    (tmp / "g.jsonl").write_text("".join(json.dumps(g) + "\n" for _, g in pairs))
    (tmp / "s.json").write_text(json.dumps({"dev": dev, "held_out": held}))
    return trainer.load(tmp / "f.jsonl", tmp / "g.jsonl", tmp / "s.json")


def pairs(sites, n=40, seed=0):
    rng = random.Random(seed)
    out = []
    for i in range(n):
        ok = rng.random() < 0.6
        out.append(case(i, sites[i % len(sites)], ok, 0 if ok else 1))
    return out


def test_split_overlap_is_refused(tmp_path):
    with pytest.raises(ValueError, match="both dev and held_out"):
        write(tmp_path, pairs(["a", "b"]), ["a", "b"], ["b"])


def test_held_out_rows_do_not_change_the_weights(tmp_path):
    base = pairs(["a", "b", "c"], 60)
    one = trainer.fit(write(tmp_path, base, ["a", "b"], ["c"]))
    flipped = [(r, {**g, "pick": 1 - g["pick"]} if r["site"] == "c" else g) for r, g in base]
    two = trainer.fit(write(tmp_path, flipped, ["a", "b"], ["c"]))
    assert one == two


def test_a_site_in_the_fixtures_but_not_in_the_split_is_refused(tmp_path):
    with pytest.raises(ValueError, match="not in the split"):
        write(tmp_path, pairs(["a", "z"]), ["a"], ["b"])


def test_fit_is_deterministic_and_the_seed_matters(tmp_path):
    rows = write(tmp_path, pairs(["a", "b", "c"], 60), ["a", "b"], ["c"])
    assert trainer.fit(rows, seed=3) == trainer.fit(rows, seed=3)
    assert trainer.fit(rows, seed=3)["weights"] != trainer.fit(rows, seed=4)["weights"]


def test_sign_constraints_hold_when_the_data_asks_for_the_opposite(tmp_path):
    # A large margin means a wrong top match here, a small one a right one; a tied count of 1 never changes.
    rng = random.Random(1)
    data = [case(i, "a", ok, 0, margin=(1 if ok else 6)) for i, ok in enumerate(rng.random() < 0.5 for _ in range(80))]
    model = trainer.fit(write(tmp_path, data, ["a"], ["b"]), l2=0.001)
    w = model["weights"]
    assert w[3] >= 0 and w[7] >= 0 and w[4] <= 0


def test_the_threshold_keeps_the_recall(tmp_path):
    # Wrong matches with a good vector exist: a threshold that rejects them all would lose correct winners.
    data = [case(i, "a", True, 0) for i in range(50)] + [case(50 + i, "a", False, 0) for i in range(10)] + [case(60 + i, "a", False, 3) for i in range(30)]
    rows = write(tmp_path, data, ["a"], ["b"])
    model = trainer.fit(rows, min_recall=0.95)
    shown = [r for r in rows]
    correct = sum(trainer.verdict(model, g) == "supported" and trainer.right(r, g) for r, g, _ in shown)
    assert correct / sum(trainer.right(r, g) for r, g, _ in shown) >= 0.95


def test_a_tie_and_no_name_match_stay_with_the_rule(tmp_path):
    rows = write(tmp_path, pairs(["a", "b"]), ["a"], ["b"])
    model = trainer.fit(rows)
    assert trainer.verdict(model, case(0, "a", True, 0, tied=2)[1]) == "ambiguous"
    assert trainer.verdict(model, case(0, "a", True, 0, status="insufficient_evidence")[1]) == "insufficient_evidence"


def test_extra_words_make_the_model_say_ambiguous(tmp_path):
    model = trainer.fit(write(tmp_path, pairs(["a", "b", "c"], 80), ["a", "b"], ["c"]))
    assert trainer.verdict(model, case(0, "a", True, 0)[1]) == "supported"
    assert trainer.verdict(model, case(0, "a", False, 1)[1]) == "ambiguous"


def test_f32_arithmetic_and_rust_text_round_trip():
    w = [trainer.f32(x) for x in (0.1, -0.2, 1 / 3, 0.0, -0.5, 0.25, 0.3, 0.0, -3.7)]
    model = {"job": "find-confidence", "schema_version": 1, "ranker_version": 1, "weights": w, "bias": trainer.f32(-0.9), "threshold": trainer.f32(0.68)}
    text = trainer.rust_text(model)
    numbers = [float(x) for x in text.split("weights: [")[1].split("]")[0].split(",")]
    assert [trainer.f32(x) for x in numbers] == w
    assert "bias: -0.9," in text and "threshold: 0.68 }" in text
    # The score adds f32 products in order; this is the value that Rust gives.
    assert trainer.score(w, model["bias"], [0, 1, 6, 4, 0, 4, 6, 0, 1]) == trainer.f32(trainer.f32(trainer.f32(trainer.f32(trainer.f32(trainer.f32(trainer.f32(trainer.f32(trainer.f32(model["bias"] + trainer.f32(w[0] * 0)) + trainer.f32(w[1] * 1)) + trainer.f32(w[2] * 6)) + trainer.f32(w[3] * 4)) + trainer.f32(w[4] * 0)) + trainer.f32(w[5] * 4)) + trainer.f32(w[6] * 6)) + trainer.f32(w[7] * 0)) + trainer.f32(w[8] * 1))
