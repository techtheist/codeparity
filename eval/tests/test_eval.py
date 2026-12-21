"""Synthetic runner checks only. No downloads or access to local benchmark snapshots."""
from contextlib import redirect_stderr, redirect_stdout
import io
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import datasets
import measure
import prepare
import run
import scenarios


class EvalTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.enterContext(patch.object(measure, "BLOBS", self.root))
        self.enterContext(patch.object(prepare, "BLOBS", self.root))

    def entry(self, text):
        sha = datasets.digest(text.encode())
        (self.root / sha).write_text(text)
        return dict(path="src/Example.java", sha256=sha)

    def test_regression_targets_require_both_locations_and_a_repair(self):
        old = "class Example {\n/**\n * @param previous test\n */\nvoid apply(int current) {}\n}"
        case = dict(id="synthetic", before=[self.entry(old)],
                    after=[self.entry(old.replace("previous", "current"))],
                    target=dict(rule="comment-param", path="src/Example.java", line=3, implementation=5))
        result = measure.evaluate(case)
        self.assertEqual(result["verdict"], "cleared")
        self.assertEqual(len(result["touched"]), 1)
        self.assertTrue(result["compared_on_edit"])
        self.assertEqual(result["gone_on_edit"], result["touched"])
        case["after"] = [self.entry("\n" + old)]
        persisted = measure.evaluate(case)
        self.assertEqual(persisted["verdict"], "persisted")
        self.assertFalse(persisted["touched"])
        self.assertFalse(persisted["gone_on_edit"])
        case["target"]["implementation"] = 6
        self.assertEqual(measure.evaluate(case)["verdict"], "miss")
        case["after"] = [self.entry("class Incomplete {")]
        incomplete = measure.evaluate(case)
        self.assertEqual(incomplete["status"], "incomplete")
        self.assertNotIn("verdict", incomplete)

    def test_paired_checks_require_links_and_verified_inputs(self):
        old = "class Example {\n/** @param one test */\nvoid apply(int one) {}\n}"
        case = dict(id="synthetic", before=[self.entry(old)], after=[self.entry(old.replace("one", "two"))])
        check = dict(kind="coordinated", path="src/Example.java", rule="comment-param")
        for side in ("before", "after"):
            check[side] = dict(sha256=case[side][0]["sha256"], line=2, implementation=3)
        self.assertEqual(measure.evaluate(case, [check])["checks"], ["passed"])
        check["after"]["implementation"] = 4
        self.assertEqual(measure.evaluate(case, [check])["checks"], ["after_mismatch"])
        check["after"]["sha256"] = "invalid"
        self.assertEqual(measure.evaluate(case, [check])["checks"], ["source_changed"])

    def test_generated_defaults_score_an_actual_repair(self):
        rows = list(scenarios.cases())
        self.assertEqual(len({c["id"] for c in rows}), 300)
        self.assertEqual(datasets.DEFAULT_LIMIT, 300)
        for row in rows[::30]:
            self.assertEqual(scenarios.grade(self.root, row), "cleared")
        case = rows[0]
        case["sources"][1] = case["sources"][0]
        self.assertEqual(scenarios.grade(self.root, case), "false_alarm")

    def test_no_coverage_and_missing_are_distinct(self):
        cases = [dict(id="a", outcome="abstain", before=[self.entry("class Fine {}")]),
                 dict(id="b", outcome="patch", skip="unsupported")]
        row = measure.summarize(cases, list(map(measure.evaluate, cases)))
        self.assertEqual((row["complete"], row["compared"], row["skipped"]), (1, 0, 1))
        self.assertEqual(row["outcomes"]["patch"]["complete"], 0)
        self.assertEqual(row["outcomes"]["abstain"]["complete"], 1)

    def test_review_list_requires_the_same_finding_to_change_and_disappear(self):
        old = "class C {\n/** @param old one */\nvoid a(int now){}\n/** @param x two */\nvoid b(int y){}\n}"
        new = old.replace("one", "changed").replace("x two", "y two")
        case = datasets.pair("10", "org/project", "a"*40, "b"*40, "src/Example.java")
        for side, data in (("before", old), ("after", new)):
            case[side][0].update(self.entry(data))
        result = measure.evaluate(case)
        self.assertEqual(len(result["touched"]), 2)
        self.assertEqual(len(result["gone_on_edit"]), 1)
        doc = run.review_list({"demo": [dict(case=case, result=result)]})
        self.assertIn("Example.java#L4", doc)
        self.assertNotIn("Example.java#L2", doc)

    def test_icpc_expands_commit_and_uses_modified_file(self):
        row = {"Id": "10", "URL": "https://github.com/owner/project/commit/abcdef0"}
        sha = "abcdef01" * 5
        body = f"From {sha} Mon\n--- /dev/null\n+++ b/New.java\n--- a/S.java\n+++ b/S.java\n"
        case = datasets.icpc_case(row, body)
        self.assertTrue(case["before"][0]["url"].endswith(f"/{sha}%5E/S.java"))
        self.assertIsNone(datasets.icpc_case(row, body + body))
        self.assertIsNone(datasets.icpc_case(row, body.replace(sha, "0" * 40)))

    def test_limits_are_nested_and_use_only_fixed_inputs(self):
        rows, n = datasets.select("fixes", None)
        self.assertEqual(n, 6)
        self.assertEqual(datasets.select("fixes", 2)[0], rows[:2])
        self.assertTrue(all(len(c[s][0]["expected"]) == 64 for c in rows for s in ("before", "after")))
        for path in ("../name.py", "/tmp/a", "src/../../file", "a\\b"):
            with self.assertRaises(ValueError):
                datasets.source("org/repo", "d" * 40, path)

    def test_offline_integrity_and_no_fallback_download(self):
        sha = self.entry("example")["sha256"]
        with patch.object(prepare, "download") as fetch:
            prepare.cache_files({"url": sha}, {"url": sha}, False, 1)
            (self.root / sha).write_text("changed")
            with self.assertRaisesRegex(ValueError, "checksum"):
                prepare.cache_files({"url": None}, {"url": sha}, False, 1)
            with self.assertRaisesRegex(ValueError, "--fetch"):
                prepare.cache_files({"url": None}, {}, False, 1)
            fetch.assert_not_called()

    def test_mismatched_baseline_stops_before_scan(self):
        report = self.root / "reference.json"
        report.write_text(json.dumps({"selection": "different"}))
        with patch("sys.argv", ["eval", "--compare", str(report)]), \
                patch.object(run, "prepare", return_value=({"suite": []}, {})), \
                patch.object(run, "measure") as scan, redirect_stdout(io.StringIO()), \
                redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            run.main()
        scan.assert_not_called()


if __name__ == "__main__":
    unittest.main()
