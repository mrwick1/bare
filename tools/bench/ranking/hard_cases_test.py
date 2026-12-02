import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).parent))
import hard_cases


def test_generator_is_deterministic_for_a_seed():
    assert hard_cases.generate(7, 25) == hard_cases.generate(7, 25)
    assert hard_cases.generate(7, 25) != hard_cases.generate(8, 25)


def test_forty_families_with_unique_verbs():
    verbs = [v for vs in hard_cases.FAMILIES.values() for v in vs]
    assert len(hard_cases.FAMILIES) == 40 and len(verbs) == len(set(verbs))


def test_split_is_frozen_30_and_10():
    split = json.loads((Path(__file__).parent / "hard-split.json").read_text())
    assert (len(split["dev"]), len(split["held_out"])) == (30, 10)
    assert set(split["dev"]).isdisjoint(split["held_out"]) and set(split["dev"]) | set(split["held_out"]) == set(hard_cases.FAMILIES)


def test_each_case_declares_its_oracle_and_the_mix_is_hard():
    rows = hard_cases.generate(1, 25)
    assert len(rows) == 1000
    assert all(r["expected"] is None or 0 <= r["expected"] < len(r["candidates"]) for r in rows)
    kinds = {r["kind"] for r in rows}
    assert {"close", "single_present", "single_absent_verb", "absent_superset", "many_present", "many_absent"} <= kinds
    many = [len(r["candidates"]) for r in rows if r["kind"].startswith("many")]
    assert min(many) >= 10 and max(many) <= 40
    assert any(len(r["candidates"]) == 1 for r in rows)
