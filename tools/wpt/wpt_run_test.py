import json
import os
import tempfile
import unittest

import wpt_run as run


class Classes(unittest.TestCase):
    def test_all_subtests_pass(self):
        self.assertEqual(run.classify_harness({"status": 0, "tests": [["a", 0], ["b", 0]]})[0], "PASS")

    def test_one_failed_subtest_fails_the_test(self):
        v, note = run.classify_harness({"status": 0, "tests": [["a", 0], ["b", 1]]})
        self.assertEqual((v, note), ("FAIL", "1/2 subtests"))

    def test_harness_error_fails_even_when_subtests_pass(self):
        self.assertEqual(run.classify_harness({"status": 1, "tests": [["a", 0]]})[0], "FAIL")

    def test_no_subtests_is_not_a_pass(self):
        self.assertEqual(run.classify_harness({"status": 0, "tests": []})[0], "FAIL")

    def test_parse_harness_decodes_names_with_quotes(self):
        res = {"status": 0, "tests": [['say "hi"]]}', 0]]}
        import urllib.parse
        text = "x\nWPT " + urllib.parse.quote(json.dumps(res), safe="") + "\n"
        self.assertEqual(run.parse_harness(text), res)
        self.assertIsNone(run.parse_harness("nothing"))


class Selection(unittest.TestCase):
    def test_test_paths(self):
        self.assertTrue(run.is_test_path("dom/a/b.html"))
        self.assertTrue(run.is_test_path("dom/a/b.any.js"))
        self.assertFalse(run.is_test_path("dom/a/b-ref.html"))
        self.assertFalse(run.is_test_path("dom/resources/b.html"))
        self.assertFalse(run.is_test_path("dom/a/b-manual.html"))
        self.assertFalse(run.is_test_path("dom/a/b.js"))

    def test_skip_reasons(self):
        self.assertIn("server feature", run.skip_reason("a.html", "fetch('x.py')", "."))
        self.assertIn("server feature", run.skip_reason("a.html", "<script src=/resources/testdriver.js>", "."))
        self.assertEqual(run.skip_reason("a.worker.js", "", "."), "worker test")
        self.assertIsNone(run.skip_reason("a.html", "<script src=/resources/testharness.js>", "."))

    def test_skip_headers_file(self):
        with tempfile.TemporaryDirectory() as d:
            open(os.path.join(d, "a.html.headers"), "w").close()
            self.assertEqual(run.skip_reason("a.html", "", d), "needs .headers file")


class Compare(unittest.TestCase):
    def test_lost_gained_missing(self):
        old = {"a": "PASS", "b": "FAIL", "c": "PASS", "d": "PASS"}
        new = {"a": "FAIL", "b": "PASS", "c": "PASS", "e": "PASS"}
        lost, gained, missing = run.compare(old, new)
        self.assertEqual(lost, [("a", "FAIL")])
        self.assertEqual(gained, [("b", "FAIL"), ("e", "new")])
        self.assertEqual(missing, ["d"])

    def test_unknown_is_not_a_gain(self):
        self.assertEqual(run.compare({"a": "FAIL"}, {"a": "UNKNOWN"}), ([], [], []))

    def test_flaky_is_ignored(self):
        self.assertEqual(run.compare({"a": "PASS"}, {"a": "FLAKY"}), ([], [], []))
        self.assertEqual(run.compare({"a": "FLAKY"}, {"a": "PASS"}), ([], [], []))

    def test_merge_runs_marks_flaky(self):
        r1 = {"a": ("PASS", ""), "b": ("FAIL", "0/1 subtests")}
        r2 = {"a": ("FAIL", ""), "b": ("FAIL", "0/1 subtests")}
        m = run.merge_runs([r1, r2])
        self.assertEqual(m["a"], ("FLAKY", "PASS|FAIL"))
        self.assertEqual(m["b"][0], "FAIL")

    def test_baseline_round_trip_is_sorted(self):
        res = {"z.html": ("PASS", "2/2 subtests"), "a.html": ("SKIP", "worker test"), "m.html": ("FAIL", "1/3 subtests")}
        text = run.format_baseline(res, ["wpt abc"])
        self.assertEqual([l.split(" ")[1] for l in text.splitlines()[1:]], ["a.html", "m.html", "z.html"])
        self.assertEqual(run.parse_baseline(text), {"z.html": "PASS", "a.html": "SKIP", "m.html": "FAIL"})


if __name__ == "__main__":
    unittest.main()
