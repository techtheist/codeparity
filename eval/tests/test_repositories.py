"""Generated controls for the repository runner. No real source material required."""
import io
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import repositories as repos


class RepositoryTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()

    def probe(self, files):
        for path, text in files.items():
            dest = self.root / path
            dest.parent.mkdir(exist_ok=True, parents=True)
            dest.write_text(text)
        return repos.audit(self.root)

    def test_scoring_requires_one_finding_with_all_evidence_and_terms(self):
        target = dict(id="example", terms=["n", "2", "4"], sites=[["a:1", "a:2"], ["b:5"]])
        finding = dict(subject="n", message="2 vs 4", fingerprint="f", kind="disagreement",
                       evidence=[dict(path="a", line=2), dict(path="b", line=5)])

        def verdict(*items, complete=True):
            return repos.score([target], dict(findings=items, complete=complete))[0]["verdict"]

        self.assertEqual(verdict(finding), "hit")
        self.assertEqual(verdict(finding, complete=False), "incomplete")
        self.assertEqual(verdict(dict(finding, kind="review")), "review")
        self.assertEqual(verdict(dict(finding, message="2 vs 40")), "miss")
        self.assertEqual(verdict(*(dict(finding, evidence=[e]) for e in finding["evidence"])), "miss")
        self.assertEqual(verdict(), "miss")

    def test_pins_and_external_only(self):
        with self.assertRaises(ValueError):
            repos.external_cache(repos.ROOT / "data")
        entry = dict(commit="a" * 40, sha256="f" * 64)
        with patch.object(repos.subprocess, "run") as fetch:
            with self.assertRaises(FileNotFoundError):
                repos.prepare(entry, self.root, False)
            (self.root / (entry["commit"] + ".tar.gz")).write_bytes(b"changed")
            with self.assertRaises(ValueError):
                repos.prepare(entry, self.root, True)
            fetch.assert_not_called()

    def test_v01_requires_same_claim_kind_and_both_evidence_roles(self):
        case = dict(id="flag", rule="flag", expected="disagreement", subject="--max",
                    terms=["3", "6"], path="app", lines=[1, 1])
        evidence = [dict(path="app", line=1, role=role) for role in ("claim", "default")]
        finding = dict(subject="--max", rule="flag", kind="disagreement", message="3 vs 6",
                       fingerprint="f", evidence=evidence)

        def passed(**edits):
            report = dict(complete=True, findings=[dict(finding, **edits)])
            return repos.score_signals([case], report)[0]["passed"]

        self.assertTrue(passed())
        self.assertFalse(passed(subject="--other"))
        self.assertFalse(passed(kind="review"))
        self.assertFalse(passed(message="3 vs 60"))
        self.assertFalse(passed(evidence=evidence[:1]))

    def test_v01_silence_needs_complete_attached_comment(self):
        case = dict(id="callback", rule="comment-param", expected="quiet", path="api.py", lines=[4, 1])
        note = dict(path="api.py", line=2, end_line=6, target=dict(line=1))
        report = dict(complete=True, comment_map=[note], findings=[])

        def passed(**edits):
            return repos.score_signals([case], dict(report, **edits))[0]["passed"]

        self.assertTrue(passed())
        self.assertFalse(passed(complete=False))
        self.assertFalse(passed(comment_map=[]))
        self.assertFalse(passed(comment_map=[dict(note, target=None)]))
        self.assertFalse(passed(findings=[dict(rule="comment-param", fingerprint="new",
                                               evidence=[dict(path="api.py", line=4)])]))

    def test_v01_cross_file_agreement_requires_exact_link_and_no_local_alarm(self):
        case = dict(id="guide", rule="runner", expected="agreement", subject="verify",
                    path="guide.md", implementation_path="mise.toml", lines=[8, 3], also=[4])
        docs = [dict(path="guide.md", line=n, role="claim") for n in (8, 4)]
        command = dict(path="mise.toml", line=3, role="command")
        link = dict(rule="runner", subject="verify", evidence=[*docs, command])

        def passed(links, findings=()):
            report = dict(complete=True, links=links, findings=findings)
            return repos.score_signals([case], report)[0]["passed"]

        self.assertTrue(passed([link]))
        self.assertFalse(passed([]))
        self.assertFalse(passed([dict(link, evidence=[docs[0], command])]))
        self.assertFalse(passed([dict(link, evidence=[*docs, dict(command, path="other.toml")])]))
        self.assertFalse(passed([dict(link, evidence=[*docs, dict(command, role="claim")])]))
        self.assertFalse(passed([link], [dict(link, fingerprint="alert")]))

    def test_archive_ignores_links_and_rejects_traversal(self):
        archive = self.root / "source.tar.gz"
        with tarfile.open(archive, "w:gz") as t:
            link = tarfile.TarInfo("proj-rev/link")
            link.type = tarfile.SYMTYPE
            link.linkname = "/tmp"
            t.addfile(link)
            t.addfile(tarfile.TarInfo("proj-rev/../bad"), io.BytesIO())
        with self.assertRaises(ValueError):
            repos.extract(archive, self.root, dict(repo="org/proj", commit="rev"))
        self.assertFalse((self.root / "proj-rev/link").is_symlink())
        self.assertFalse((self.root / "bad").exists())

    def test_flag_controls_and_named_constants(self):
        doc = """| Flag | Default |
| -a | 4 |
| -b | 0.0 |
| -c | (required) |
| -d | "old" |
| -e | true |
| -f | 4 |
"""
        code = '''package main
import "flag"
const Greeting = "new"
func main(){
a := flag.Int("a", 7, "number")
b := flag.Float64("b", 0, "rate")
c := flag.String("c", "", "name")
d := flag.String("d", Greeting, "salutation")
e := flag.Bool("e", true, "enabled")
f := flag.Int("f", compute(), "dynamic")
}
'''
        result = self.probe({"README.md": doc, "main.go": code})
        hits = {f["subject"]: f for f in result["findings"]}
        self.assertEqual(set(hits), {"-a", "-d"})
        self.assertEqual(len(hits["-d"]["evidence"]), 3)
        self.assertEqual(len(result["links"]), 2)
        fixed = doc.replace(" 4 |", " 7 |").replace("old", "new")
        self.assertFalse(self.probe({"README.md": fixed})["findings"])

    def test_conflicting_step_needs_same_context_and_resolved_alternative(self):
        files = {"AGENTS.md": "### Edit\n1. `old/ui/index.ts`",
                 "CLAUDE.md": "### Edit\n2. `src/ui/index.ts`"}
        self.assertFalse(self.probe(files)["findings"])
        self.assertEqual(self.probe({"src/ui/index.ts": ""})["findings"][0]["kind"], "review")
        self.assertFalse(self.probe({"CLAUDE.md": "### Archive\n2. `src/ui/index.ts`"})["findings"])

    def test_command_lead_disappears_with_alias_or_ambiguity(self):
        files = {"AGENTS.md": "`pytest tests/unit`", "Makefile": "\tpytest tests/x/unit",
                 "tests/x/unit/test.py": ""}
        self.assertEqual(len(self.probe(files)["findings"]), 1)
        self.assertFalse(self.probe({"tests/y/unit/file.py": "",
                                     "Makefile": "\tpytest tests/x/unit tests/y/unit"})["findings"])
        self.assertFalse(self.probe({"Makefile": files["Makefile"], "tests/unit/file.py": ""})["findings"])
