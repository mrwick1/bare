import importlib.util
import json
from pathlib import Path
import random
import re

import pytest

ROOT = Path(__file__).resolve().parents[3]
spec = importlib.util.spec_from_file_location("find_trainer", ROOT / "tools" / "train-find-confidence.py")
trainer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(trainer)


def row(i, site, ok, extra=0, exact=0, tied=1, status="supported", split="dev"):
    """A case and its run result. A right winner has few extra words and an exact name; a wrong one has many extra words."""
    features = {"role_overlap": 0.0, "name_overlap": 1.0 if ok else 0.5, "context_overlap": 0.0, "margin": 1.0, "tied_best": tied, "candidates": 100,
                "coverage": 1.0 if ok else 0.5, "exact_name": exact, "extra_words": extra}
    return {"id": i, "site": site, "split": split, "expected": "x"}, {"id": i, "status": status, "right": ok, "features": features, "shadow": None}


def data(n=120, seed=0, sites=("a", "b", "c", "d", "e", "f")):
    rng = random.Random(seed)
    out = []
    for i in range(n):
        ok = rng.random() < 0.6
        out.append(row(i, sites[i % len(sites)], ok, extra=0 if ok else 12, exact=int(ok and rng.random() < 0.5)))
    return out


def test_held_out_rows_do_not_change_the_model():
    dev = data()
    held = [row(1000 + i, "z", bool(i % 2), split="held_out") for i in range(30)]
    flipped = [(c, {**r, "right": not r["right"]}) for c, r in held]
    one = trainer.fit(dev + held, steps=40)
    two = trainer.fit(dev + flipped, steps=40)
    assert one[0] == two[0] and one[1] == two[1]


def test_a_run_with_no_dev_row_is_refused():
    with pytest.raises(ValueError, match="no dev rows"):
        trainer.fit([row(0, "z", True, split="held_out")], steps=1)


def test_fit_is_deterministic():
    assert trainer.fit(data(), steps=40)[0] == trainer.fit(data(), steps=40)[0]


def test_the_model_separates_the_classes_within_the_rule_errors():
    rows = data()
    model, table, _ = trainer.fit(rows, steps=300)
    assert model["trained_on"]["rule_errors"] == sum(not r["right"] for _, r in rows) and model["schema_version"] == trainer.SCHEMA
    # The score is 0 or more for a right winner of this data, and under 0 for a wrong one with many extra words.
    assert trainer.verdict(model, row(0, "a", True, extra=0, exact=1)[1]) == "supported"
    assert trainer.verdict(model, row(0, "a", False, extra=12)[1]) == "ambiguous"
    assert "model (out of fold)" in table


def test_a_tie_and_no_name_match_stay_with_the_rule():
    model = trainer.fit(data(), steps=40)[0]
    assert trainer.verdict(model, row(0, "a", True, tied=2)[1]) == "ambiguous"
    assert trainer.verdict(model, row(0, "a", True, status="insufficient_evidence")[1]) == "insufficient_evidence"


def test_pick_threshold_takes_the_most_right_winners_within_the_errors():
    scored = [(10, True), (9, True), (8, False), (7, True), (6, False), (5, True)]
    assert trainer.pick_threshold(scored, 0) == 9
    assert trainer.pick_threshold(scored, 1) == 7
    assert trainer.pick_threshold(scored, 2) == 5
    # Nothing is `supported` when even the best winner is wrong and no error is allowed.
    assert trainer.pick_threshold([(3, False), (2, True)], 0) == 4


def test_curve_gives_one_point_per_score():
    assert trainer.curve([(3, True), (3, False), (1, True)]) == [(1, 1, 3), (1, 2, 1)]


def test_a_weight_that_does_not_fit_in_i8_is_refused():
    with pytest.raises(ValueError, match="i8"):
        trainer.quantize([8.5] + [0.0] * (trainer.TOTAL - 1), 0.0)
    assert trainer.quantize([0.1, -0.2], 0.3) == {"weights": [2, -3], "bias": 5}


def test_active_gives_one_index_per_feature_and_edges_make_bins():
    f = {"role_overlap": 0.0, "name_overlap": 1.0, "context_overlap": 0.45, "margin": 0.0, "tied_best": 1, "candidates": 500, "coverage": 0.75,
         "exact_name": 1, "extra_words": 100}
    bins = [i - o for i, o in zip(trainer.active(f), trainer.OFFSETS)]
    assert bins == [0, 10, 4, 0, 0, 0, 4, 1, 9]
    assert trainer.TOTAL == sum(len(e) + 1 for e in trainer.EDGES)


def test_the_committed_weights_have_one_entry_per_bin():
    text = (ROOT / "crates/drive/src/findmodel_weights.rs").read_text()
    weights = [x for x in re.search(r"weights: \[(.*?)\]", text, re.S)[1].replace("\n", " ").split(",") if x.strip()]
    assert len(weights) == trainer.TOTAL
    assert f"schema: {trainer.SCHEMA}" in text


def test_rust_text_has_the_weights_and_the_folded_bias():
    model = {"job": "find-confidence", "schema_version": 2, "ranker_version": 1, "weights": list(range(-3, 20)), "bias": -4}
    text = trainer.rust_text(model)
    assert [int(x) for x in re.search(r"weights: \[(.*?)\]", text, re.S)[1].replace("\n", " ").split(",") if x.strip()] == model["weights"]
    assert "bias: -4 }" in text and "schema: 2" in text


def test_parity_finds_a_bin_or_verdict_the_build_did_not_agree_on():
    model = {"weights": [0] * trainer.TOTAL, "bias": 3}
    case, result = row(0, "a", True)
    result["features"]["bins"] = [trainer.active(result["features"])[i] - o for i, o in enumerate(trainer.OFFSETS)]
    result["shadow"] = {"model": "supported", "score": 3 / trainer.SCALE}
    assert trainer.parity([(case, result)], model) == (1, [])
    result["shadow"] = {"model": "ambiguous", "score": 3 / trainer.SCALE}
    assert len(trainer.parity([(case, result)], model)[1]) == 1
    result["shadow"] = {"model": "supported", "score": 3 / trainer.SCALE}
    result["features"]["bins"][0] += 1
    assert len(trainer.parity([(case, result)], model)[1]) == 1


def test_load_drops_failed_and_unreachable_runs(tmp_path):
    (tmp_path / "c.jsonl").write_text("".join(json.dumps({"id": i, "split": "dev", "site": "a", "expected": None}) + "\n" for i in range(4)))
    runs = [{"id": 0, "status": "supported", "right": False}, {"id": 1, "error": "x"}, {"id": 2, "unreachable": True}, {"id": 3, "status": None}]
    (tmp_path / "r.jsonl").write_text("".join(json.dumps(r) + "\n" for r in runs))
    assert [c["id"] for c, _ in trainer.load(tmp_path / "c.jsonl", tmp_path / "r.jsonl")] == [0]
