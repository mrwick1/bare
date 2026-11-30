import importlib.util
from pathlib import Path
import sys

TRAINER_PATH = Path(__file__).resolve().parents[2] / "train-element-ranker.py"
spec = importlib.util.spec_from_file_location("trainer", TRAINER_PATH)
trainer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(trainer)


def test_absent_target_and_invalid_model_response():
    candidate = {"text": "Reserve Blue Atlas", "features": [0, 0.5, 0.5]}
    rows = [
        {"query": "missing", "candidates": [candidate], "expected": None},
        {"query": "empty", "candidates": [], "expected": None},
    ]
    command = [sys.executable, "-c", "import json,sys; print('null' if json.load(sys.stdin)['candidates'] else '0')"]
    result = trainer.evaluate(rows, trainer.BASELINE, command)
    assert result["absent_cases"] == 2
    assert result["local_llm_errors"] == 1
    assert result["top1_hits"] == {"exact_order": 1, "default_weights": 1, "trained_weights": 1, "local_llm": 1}
    assert result["absent_false_picks"] == {"exact_order": 1, "default_weights": 1, "trained_weights": 1, "local_llm": 0}


def test_fixture_sites_are_disjoint():
    directory = Path(__file__).parent
    sites = [{row["site"] for row in trainer.records(directory / name)} for name in ("feedback.jsonl", "held-out.jsonl")]
    assert sites[0].isdisjoint(sites[1])
