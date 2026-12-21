import json
import unittest
from collections import defaultdict

import corpus


class Behavior(unittest.TestCase):
    def test_overlap_is_ambiguous(self):
        self.assertEqual(corpus.locate("aaaa", "aaa", 3), ("ambiguous", None))
        self.assertEqual(corpus.locate("aaaa", "aaa", 1), ("exact", 1))

    def test_repair_requires_a_unique_literal(self):
        self.assertEqual(corpus.locate("👋Привет", "Привет", 4), ("unique_repair", 1))
        self.assertEqual(corpus.locate("中文", "", 0), ("missing", None))
        self.assertEqual(corpus.locate("中文", "华", 0), ("missing", None))

    def test_votes(self):
        self.assertEqual(corpus.vote_tier(1, 0), "hold")
        self.assertEqual(corpus.vote_tier(2, 1), "split_vote")
        self.assertEqual(corpus.vote_tier(2, 0), "two_only")
        self.assertEqual(corpus.vote_tier(3, 0), "unanimous_3plus")


def rows(name):
    with (corpus.OUT / (name + ".jsonl")).open(encoding="utf-8") as f:
        for line in f:
            yield json.loads(line)


class Snapshot(unittest.TestCase):
    def test_inputs(self):
        corpus.verify()

    def test_answers(self):
        for r in rows("tydi/questions"):
            for a in r["answers"]:
                i, t = a["start"], a["text"]
                if i is None:
                    self.assertEqual(r["tier"], "hold")
                else:
                    self.assertEqual(r["context"][i:i+len(t)], t)
                    if r["tier"] == "exact":
                        self.assertEqual(i, a["supplied"])

    def test_translations(self):
        langs, refs = defaultdict(set), defaultdict(set)
        for r in rows("xnli-noncommercial/dev"):
            langs[r["pair"]].add(r["lang"])
            refs[r["pair"]].add((r["family"], r["label"], tuple(r["reference_votes"])))
        self.assertEqual(len(langs), 2490)
        self.assertTrue(all(len(v) == 15 for v in langs.values()))
        self.assertTrue(all(len(v) == 1 for v in refs.values()))
        self.assertEqual(sum(next(iter(v))[2].count(next(iter(v))[1]) < 3 for v in refs.values()), 178)

    def test_no_pair_is_a_verdict(self):
        idx = {r["id"]: r for r in rows("redfm/relations")}
        pairs = {p["id"]: p for p in rows("redfm/pairs")}
        self.assertEqual(len(pairs), 1626)
        for p in pairs.values():
            a, b = idx[p["left"]], idx[p["right"]]
            self.assertNotEqual(a["lang"], b["lang"])
            self.assertIsNone(p["verdict"])
            for r in (a, b):
                self.assertEqual(r["tier"], "unanimous_3plus")
                self.assertEqual((p["subject"], p["predicate"]), (r["subject"]["uri"], r["predicate"]))
                for key in ("subject", "object"):
                    span = r[key]
                    self.assertEqual(r["passage"][span["start"]:span["end"]], span["text"])
        sample = list(rows("redfm/review-template"))
        self.assertEqual(len(sample), 24)
        self.assertEqual(sum(pairs[r["id"]]["same_object"] for r in sample), 12)
        self.assertEqual(len({(pairs[r["id"]]["subject"], r["property"]) for r in sample}), 24)
        for item in sample:
            self.assertIsNone(item["verdict"])
            self.assertNotIn("same_object", item)
            self.assertNotIn("yes", item["left"])
            self.assertNotIn("tier", item["right"])
