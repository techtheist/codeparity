"""Generated controls only. No human labels enter these tests."""
import json
from pathlib import Path
import tempfile
import unittest

from independent import predictions, read_labels, score


class IndependentTests(unittest.TestCase):
    def test_unknowns_and_incomplete_sources_are_not_negatives(self):
        source = dict(cohort="independent", source_id="fixture", revision="a", license="MIT")
        sites = [dict(source, path="doc.md", line=i, rule="sample", label=v)
                 for i, v in enumerate(["yes", "no", "yes", "no", "unknown", "yes"], 1)]
        a = dict(cohort="independent", reviewer="a", sites=sites)
        b = dict(a, reviewer="b", sites=sites[:-1]+[dict(sites[-1], label="no")])
        with tempfile.TemporaryDirectory() as folder:
            manifest = Path(folder) / "sources.json"
            manifest.write_text(json.dumps([dict(source, report="result.json", indexed_paths=["doc.md"])]))
            report = manifest.parent / "result.json"
            result = dict(schema="review/1", complete=True, filtered=False, engine={"adapter":"fixture"},
                          findings=[dict(rule="sample", evidence=[dict(path="doc.md", line=i)
                                                                  for i in (1, 2, 5, 6)])])
            report.write_text(json.dumps(result))
            detected = predictions(manifest, read_labels(a))
            self.assertEqual(score(a, b, detected), dict(precision=.5, recall=.5,
                             counts=dict(tp=1, fp=1, fn=1, tn=1, unknown=2)))
            self.assertIsNone(score(a, b, {})["recall"])
            manifest.write_text(json.dumps([dict(source, report="result.json")]))
            self.assertEqual(predictions(manifest, read_labels(a)), {})
            report.write_text(json.dumps(dict(result, filtered=True)))
            with self.assertRaises(ValueError):
                predictions(manifest, read_labels(a))
            for invalid in [a, dict(b, cohort="development"), dict(b, sites=sites[:-1])]:
                with self.assertRaises(ValueError):
                    score(a, invalid, detected)
