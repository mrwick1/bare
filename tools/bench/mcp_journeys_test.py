from mcp_journeys import summarize


def test_summarize_uses_nearest_rank_and_counts_failed_attempts():
    calls = [{"tool": "find", "ns": i, "status": "ok"} for i in range(1, 20)]
    calls.extend([
        {"tool": "find", "ns": 20, "status": "error"},
        {"tool": "find", "ns": 1000, "status": "missing"},
        {"tool": "read", "ns": 1000, "status": "missing"},
    ])
    result = summarize([{"calls": calls[:19], "failures": []},
                        {"calls": calls[19:], "failures": ["no reply"]}])
    assert result["calls_per_success"] == 22
    assert result["tools"] == {
        "find": {"calls": 21, "replies": 20, "failed": 2, "p95_ns": 19},
        "read": {"calls": 1, "replies": 0, "failed": 1, "p95_ns": None},
    }
